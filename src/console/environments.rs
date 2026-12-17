use std::collections::BTreeMap;

use laravel::console::{Console, command};
use laravel::task;
use laravel::time::ToSpan;
use laravel::validation::InvalidInput;

use crate::actions::environments::{self, NewEnvironment, Removal};
use crate::config::preview;
use crate::models::{Environment, EnvironmentStatus, SavePoint};
use crate::support::refresh::Refresher;
use crate::support::{database, hosting, source_control};

/// List the preview environments.
#[command("preview:list")]
pub async fn list(
    /// Include deleted environments.
    #[arg(long)]
    all: bool,
    console: &mut Console,
) -> laravel::Result<()> {
    let mut query = Environment::query().order_by(Environment::created_at.desc());

    if !all {
        query = query.filter(Environment::active_name.is_not_null());
    }

    let environments = query.get().await?;

    if environments.is_empty() {
        console.info("There are no environments yet.");

        return Ok(());
    }

    console.table(
        ["Name", "Server", "Status", "Sites", "Created"],
        environments.iter().map(|environment| {
            [
                environment.name.clone(),
                environment.server.clone(),
                environment.status.label().to_owned(),
                environment
                    .sites
                    .iter()
                    .map(|site| site.url.clone())
                    .collect::<Vec<_>>()
                    .join("\n"),
                environment.created_at.strftime("%Y-%m-%d %H:%M").to_string(),
            ]
        }),
    );

    Ok(())
}

/// Create a preview environment.
#[command("preview:create")]
pub async fn create(
    /// The environment's name: lowercase letters, numbers and dashes.
    name: String,
    /// The lab server to use, if not the default.
    #[arg(long)]
    server: Option<String>,
    /// Start a site from another branch, as site=branch. Repeat for more sites.
    #[arg(long, value_name = "SITE=BRANCH")]
    from: Vec<String>,
    /// Wait until the environment is ready.
    #[arg(long)]
    wait: bool,
    console: &mut Console,
) -> laravel::Result<u8> {
    let mut starting_points = BTreeMap::new();

    for pair in from {
        let Some((site, branch)) = pair.split_once('=') else {
            console.error(format!("`{pair}` should look like site=branch."));

            return Ok(1);
        };

        if !source_control::is_safe_ref(branch) {
            console.error(format!("`{branch}` isn't a valid branch name."));

            return Ok(1);
        }

        starting_points.insert(site.to_owned(), branch.to_owned());
    }

    let created = environments::create(
        NewEnvironment {
            name,
            server,
            from: starting_points,
        },
        None,
    )
    .await;

    let environment = match created {
        Ok(environment) => environment,
        Err(error) => return refused(console, error),
    };

    console.success(format!("Setting up {}.", environment.name));

    finish(console, environment, wait).await
}

/// Reset an environment's database to a fresh copy.
#[command("preview:reset")]
pub async fn reset(
    /// The environment's name.
    name: String,
    /// Wait until the reset finishes.
    #[arg(long)]
    wait: bool,
    console: &mut Console,
) -> laravel::Result<u8> {
    let environment = find(&name).await?;

    if let Err(error) = environments::reset(environment.clone(), None).await {
        return refused(console, error);
    }

    console.success(format!("Resetting the {name} database."));

    finish(console, environment, wait).await
}

/// Redeploy an environment's sites.
#[command("preview:redeploy")]
pub async fn redeploy(
    /// The environment's name.
    name: String,
    /// Wait until the deploys finish.
    #[arg(long)]
    wait: bool,
    console: &mut Console,
) -> laravel::Result<u8> {
    let environment = find(&name).await?;

    if let Err(error) = environments::redeploy(environment.clone(), None).await {
        return refused(console, error);
    }

    console.success(format!("Redeploying {name}."));

    finish(console, environment, wait).await
}

/// Save an environment's database so you can go back to it later.
#[command("preview:save")]
pub async fn save(
    /// The environment's name.
    name: String,
    /// A note about what's in the save point.
    #[arg(long)]
    label: Option<String>,
    /// Wait until the save finishes.
    #[arg(long)]
    wait: bool,
    console: &mut Console,
) -> laravel::Result<u8> {
    let environment = find(&name).await?;

    if let Err(error) = environments::save(environment.clone(), label, None).await {
        return refused(console, error);
    }

    console.success(format!("Saving the {name} database."));

    finish(console, environment, wait).await
}

/// Put an environment's database back to a save point, or list its save points.
#[command("preview:restore")]
pub async fn restore(
    /// The environment's name.
    name: String,
    /// The save point to go back to. Leave it out to list them.
    save_point: Option<String>,
    /// Wait until the restore finishes.
    #[arg(long)]
    wait: bool,
    console: &mut Console,
) -> laravel::Result<u8> {
    let environment = find(&name).await?;
    let save_points = environment
        .save_points()
        .order_by(SavePoint::created_at.desc())
        .get()
        .await?;

    let Some(wanted) = save_point else {
        if save_points.is_empty() {
            console.info(format!("{name} has no save points."));
        } else {
            console.table(
                ["Save point", "Note"],
                save_points
                    .iter()
                    .map(|point| [point.name.clone(), point.label.clone()]),
            );
        }

        return Ok(0);
    };

    let Some(point) = save_points
        .into_iter()
        .find(|point| point.name == wanted || point.label == wanted)
    else {
        console.error(format!("{name} has no save point called `{wanted}`."));

        return Ok(1);
    };

    if let Err(error) = environments::restore(point, None).await {
        return refused(console, error);
    }

    console.success(format!("Restoring the {name} database."));

    finish(console, environment, wait).await
}

/// Delete an environment: its sites, its database and its branches.
#[command("preview:delete")]
pub async fn delete(
    /// The environment's name.
    name: String,
    /// Delete branches even if they have work that isn't merged.
    #[arg(long)]
    with_branches: bool,
    /// Keep the Linux users the environment's sites were given.
    #[arg(long)]
    keep_users: bool,
    /// Wait until everything is removed.
    #[arg(long)]
    wait: bool,
    console: &mut Console,
) -> laravel::Result<u8> {
    let environment = find(&name).await?;

    let removal = Removal {
        branches: with_branches,
        users: !keep_users,
    };

    if let Err(error) = environments::delete(environment.clone(), removal, None).await {
        return refused(console, error);
    }

    console.success(format!("Deleting {name}."));

    finish(console, environment, wait).await
}

/// Remove old golden database copies that no environment uses any more.
#[command("preview:prune")]
pub async fn prune(console: &mut Console) -> laravel::Result<()> {
    let preview = preview::preview()?;

    for server in &preview.servers {
        let removed = database::for_server(server)?.prune().await?;

        if removed.is_empty() {
            console.info(format!("{}: nothing to remove.", server.name));
        }

        for snapshot in removed {
            console.line(format!("{}: removed {snapshot}", server.name));
        }
    }

    Ok(())
}

/// Check the config file and, unless --offline, that each provider can be reached.
#[command("preview:check")]
pub async fn check(
    /// Only check the config file.
    #[arg(long)]
    offline: bool,
    console: &mut Console,
) -> laravel::Result<u8> {
    let preview = match preview::preview() {
        Ok(preview) => preview,
        Err(problems) => {
            console.error("The config file has problems:");

            for problem in problems.0.iter() {
                console.line(format!("  - {problem}"));
            }

            return Ok(1);
        }
    };

    console.success("The config file is valid.");

    if offline {
        return Ok(0);
    }

    let mut failures = 0;

    for server in &preview.servers {
        let hosting = hosting::for_server(server)?;

        report(
            console,
            &mut failures,
            &format!("Reach {}", server.name),
            hosting.check().await,
        );

        for (key, template) in &server.templates {
            report(
                console,
                &mut failures,
                &format!("Read the {key} template site on {}", server.name),
                hosting.template(template).await.map(drop),
            );
        }

        report(
            console,
            &mut failures,
            &format!("Check the {} database", server.name),
            database::for_server(server)?.check().await.map(drop),
        );

        if let Ok(refresher) = Refresher::for_server(server)
            && refresher.cleans()
        {
            report(
                console,
                &mut failures,
                &format!("Check the cleaning room for {}", server.name),
                refresher.check_room().await,
            );
        }
    }

    for site in &preview.sites {
        let Some(account) = preview.source_control(&site.source_control) else {
            continue;
        };

        report(
            console,
            &mut failures,
            &format!("Reach {}", site.repository),
            source_control::for_account(account)?.check(&site.repository).await,
        );
    }

    Ok(u8::from(failures > 0))
}

async fn find(name: &str) -> laravel::Result<Environment> {
    Environment::first_where(Environment::active_name.eq(name))
        .await?
        .ok_or_else(|| laravel::Error::msg(format!("There's no environment called `{name}`.")))
}

async fn finish(console: &mut Console, environment: Environment, wait: bool) -> laravel::Result<u8> {
    if !wait {
        console.info("Follow along with `preview:list` or in the browser.");

        return Ok(0);
    }

    let mut last = None;

    loop {
        let Some(current) = Environment::find(environment.id).await? else {
            return Ok(0);
        };

        if last != Some(current.status) {
            console.step(current.status.label());
            last = Some(current.status);
        }

        match current.status {
            EnvironmentStatus::Failed => {
                console.error(current.failure.unwrap_or_else(|| "Something went wrong.".into()));

                return Ok(1);
            }
            status if !status.is_busy() => {
                if let Some(notice) = current.notice {
                    console.info(notice);
                }

                for site in current.sites.iter() {
                    console.line(format!("{}: {}", site.key, site.url));
                }

                return Ok(0);
            }
            _ => task::sleep(3.seconds()).await,
        }
    }
}

fn report(console: &mut Console, failures: &mut u32, what: &str, result: laravel::Result<()>) {
    match result {
        Ok(()) => console.success(what),
        Err(error) => {
            *failures += 1;
            console.error(format!("{what}: {error}"));
        }
    }
}

pub(super) fn refused(console: &mut Console, error: laravel::Error) -> laravel::Result<u8> {
    let Some(invalid) = error.downcast_ref::<InvalidInput>() else {
        return Err(error);
    };

    for message in invalid.errors().values().flatten() {
        console.error(message);
    }

    Ok(1)
}
