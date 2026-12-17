use std::collections::BTreeMap;

use laravel::model::{create, update};
use laravel::time::ToSpan;
use laravel::validation::InvalidInput;
use laravel::workflow::{self, PendingStart, Started, Workflow};

use crate::config::preview::{self, Preview, Server};
use crate::models::{Environment, EnvironmentSite, EnvironmentStatus, SavePoint, User};
use crate::support::placeholders;
use crate::workflows::{
    CreateEnvironment, DeleteEnvironment, RedeployEnvironment, ResetEnvironment, RestoreEnvironment, SaveEnvironment,
};

pub struct NewEnvironment {
    pub name: String,
    pub server: Option<String>,
    pub from: BTreeMap<String, String>,
}

pub async fn create(new: NewEnvironment, user: Option<&User>) -> laravel::Result<Environment> {
    let preview = preview::preview()?;
    let server_name = new.server.clone().unwrap_or_else(|| preview.default_server.clone());
    let mut errors = InvalidInput::new();

    if !Environment::is_valid_name(&new.name) {
        errors.add(
            "name",
            "Use 2 to 20 lowercase letters, numbers and single dashes, starting with a letter.",
        );
    } else if Environment::query()
        .filter(Environment::active_name.eq(&new.name))
        .exists()
        .await?
    {
        errors.add("name", "There's already an environment with this name.");
    }

    let Some(server) = preview.server(&server_name) else {
        errors.add("server", "Pick one of the lab servers.");

        return Err(errors.into());
    };

    let active = Environment::query()
        .filter(Environment::server.eq(&server.name) & Environment::active_name.is_not_null())
        .count()
        .await?;

    if active >= u64::from(server.max_environments) {
        errors.add(
            "name",
            format!(
                "{} already has {} environments, which is as many as it can hold. Delete one first.",
                server.name, server.max_environments
            ),
        );
    }

    for key in new.from.keys() {
        if preview.site(key).is_none() {
            errors.add("from", format!("There's no site called `{key}`."));
        }
    }

    if !errors.is_empty() {
        return Err(errors.into());
    }

    let sites = plan_sites(&preview, server, &new.name, &new.from);
    let mut environment = insert(&new.name, server, sites, user).await?;

    let started = CreateEnvironment {
        environment_id: environment.id,
    }
    .start()
    .unique(unique_key(&environment))
    .attribute("environment", environment.name.clone())
    .attribute("environment_id", environment.id.to_string())
    .attribute("by", performer(user))
    .await?;

    update!(environment {
        run_id: Some(started.id())
    })
    .await?;

    Ok(environment)
}

pub async fn reset(environment: Environment, user: Option<&User>) -> laravel::Result<()> {
    ensure_idle(&environment)?;
    ensure_database_driver(&environment, "be reset")?;

    start(environment, EnvironmentStatus::Resetting, user, |id| {
        ResetEnvironment { environment_id: id }.start()
    })
    .await
}

pub async fn redeploy(environment: Environment, user: Option<&User>) -> laravel::Result<()> {
    ensure_idle(&environment)?;

    start(environment, EnvironmentStatus::Redeploying, user, |id| {
        RedeployEnvironment { environment_id: id }.start()
    })
    .await
}

pub async fn save(environment: Environment, label: Option<String>, user: Option<&User>) -> laravel::Result<()> {
    ensure_idle(&environment)?;
    ensure_database_driver(&environment, "keep save points")?;

    let point = laravel::now().strftime("%Y%m%d-%H%M%S").to_string();
    let label = label
        .filter(|label| !label.trim().is_empty())
        .unwrap_or_else(|| format!("Saved {}", laravel::now().strftime("%-d %b %Y, %-I:%M %p")));
    let user_id = user.map(|user| user.id);

    start(environment, EnvironmentStatus::Saving, user, move |id| {
        SaveEnvironment {
            environment_id: id,
            point,
            label,
            user_id,
        }
        .start()
    })
    .await
}

pub async fn restore(save_point: SavePoint, user: Option<&User>) -> laravel::Result<()> {
    let environment = Environment::find_or_fail(save_point.environment_id).await?;

    ensure_idle(&environment)?;

    start(environment, EnvironmentStatus::Restoring, user, move |id| {
        RestoreEnvironment {
            environment_id: id,
            save_point_id: save_point.id,
        }
        .start()
    })
    .await
}

pub async fn forget(save_point: SavePoint) -> laravel::Result<()> {
    let environment = Environment::find_or_fail(save_point.environment_id).await?;

    ensure_idle(&environment)?;

    let server = server(&environment)?;
    crate::support::database::for_server(&server)?
        .forget(&environment.name, &save_point.name)
        .await?;

    save_point.delete().await?;

    Ok(())
}

pub struct Removal {
    pub branches: bool,
    pub users: bool,
}

pub async fn delete(mut environment: Environment, removal: Removal, user: Option<&User>) -> laravel::Result<()> {
    if environment.status == EnvironmentStatus::Deleted {
        return Ok(());
    }

    let mut delay = 0.seconds();

    if environment.status.is_busy()
        && let Some(run_id) = environment.run_id
    {
        workflow::cancel(run_id)
            .reason(format!("{} asked to delete the environment", performer(user)))
            .await?;

        delay = 15.seconds();
    }

    let started = DeleteEnvironment {
        environment_id: environment.id,
        with_branches: removal.branches,
        remove_users: removal.users,
    }
    .start()
    .unique(unique_key(&environment))
    .attribute("environment", environment.name.clone())
    .attribute("environment_id", environment.id.to_string())
    .attribute("by", performer(user))
    .delay(delay)
    .await?;

    let Started::New(run_id) = started else {
        return Err(already_busy());
    };

    update!(environment {
        status: EnvironmentStatus::Deleting,
        run_id: Some(run_id),
        failure: None,
    })
    .await?;

    Ok(())
}

pub async fn retry(mut environment: Environment) -> laravel::Result<()> {
    let Some(run_id) = environment.run_id else {
        return Err(refused("There's nothing to try again."));
    };

    let Some(run) = workflow::find(run_id).await? else {
        return Err(refused("There's nothing to try again."));
    };

    let status = match run.workflow() {
        "environments.create" => EnvironmentStatus::Creating,
        "environments.reset" => EnvironmentStatus::Resetting,
        "environments.redeploy" => EnvironmentStatus::Redeploying,
        "environments.save" => EnvironmentStatus::Saving,
        "environments.restore" => EnvironmentStatus::Restoring,
        _ => EnvironmentStatus::Deleting,
    };

    if !workflow::retry(run_id).await? {
        return Err(refused("This can't be tried again. Delete the environment instead."));
    }

    update!(environment { status, failure: None }).await?;

    Ok(())
}

pub async fn mark(environment_id: u64, status: EnvironmentStatus) -> laravel::Result<()> {
    let mut environment = Environment::find_or_fail(environment_id).await?;

    if is_being_deleted(&environment) {
        return Ok(());
    }

    update!(environment { status, failure: None }).await?;

    Ok(())
}

pub async fn mark_failed(environment_id: u64, error: &laravel::Error) -> laravel::Result<()> {
    match Environment::find(environment_id).await? {
        Some(environment) if !is_being_deleted(&environment) => record_failure(environment, error).await,
        _ => Ok(()),
    }
}

pub async fn mark_delete_failed(environment_id: u64, error: &laravel::Error) -> laravel::Result<()> {
    match Environment::find(environment_id).await? {
        Some(environment) if environment.status != EnvironmentStatus::Deleted => {
            record_failure(environment, error).await
        }
        _ => Ok(()),
    }
}

async fn record_failure(mut environment: Environment, error: &laravel::Error) -> laravel::Result<()> {
    update!(environment {
        status: EnvironmentStatus::Failed,
        failure: Some(error.to_string()),
    })
    .await?;

    Ok(())
}

fn is_being_deleted(environment: &Environment) -> bool {
    matches!(
        environment.status,
        EnvironmentStatus::Deleting | EnvironmentStatus::Deleted
    )
}

pub fn server(environment: &Environment) -> laravel::Result<Server> {
    let preview = preview::preview()?;

    preview.server(&environment.server).cloned().ok_or_else(|| {
        laravel::Error::msg(format!(
            "the server `{}` isn't in the config any more",
            environment.server
        ))
    })
}

pub fn plan_sites(
    preview: &Preview,
    server: &Server,
    name: &str,
    from: &BTreeMap<String, String>,
) -> Vec<EnvironmentSite> {
    let mut values = BTreeMap::from([
        ("name".to_owned(), name.to_owned()),
        ("server.domain".to_owned(), server.domain.clone()),
    ]);

    for site in &preview.sites {
        let lets_encrypt = site.lets_encrypt.unwrap_or(server.lets_encrypt);
        let mut site_values = values.clone();
        site_values.insert("site".to_owned(), site.key.clone());

        let domain = format!(
            "{}.{}",
            placeholders::expand(&site.subdomain, &site_values),
            server.domain
        );
        let scheme = if lets_encrypt { "https" } else { "http" };

        values.insert(format!("sites.{}.url", site.key), format!("{scheme}://{domain}"));
        values.insert(format!("sites.{}.domain", site.key), domain);
    }

    preview
        .sites
        .iter()
        .map(|site| {
            let mut values = values.clone();
            values.insert("site".to_owned(), site.key.clone());

            EnvironmentSite {
                key: site.key.clone(),
                domain: values[&format!("sites.{}.domain", site.key)].clone(),
                url: values[&format!("sites.{}.url", site.key)].clone(),
                repository: site.repository.clone(),
                source_control: site.source_control.clone(),
                branch: placeholders::expand(&preview.branch, &values),
                from: from.get(&site.key).cloned().unwrap_or_else(|| site.from.clone()),
                template_id: server.templates.get(&site.key).cloned().unwrap_or_default(),
                user: site
                    .isolated_user
                    .as_ref()
                    .map_or_else(|| server.user.clone(), |pattern| placeholders::expand(pattern, &values)),
                isolated: site.isolated_user.is_some(),
                owns_user: site
                    .isolated_user
                    .as_ref()
                    .is_some_and(|pattern| pattern.contains("{name}")),
                database: site.database,
                redis: site.redis,
                lets_encrypt: site.lets_encrypt.unwrap_or(server.lets_encrypt),
                horizon: site.horizon,
                scheduler: site.scheduler,
                env: site
                    .env
                    .iter()
                    .map(|(key, value)| (key.clone(), placeholders::expand(value, &values)))
                    .collect(),
                site_id: None,
            }
        })
        .collect()
}

async fn insert(
    name: &str,
    server: &Server,
    sites: Vec<EnvironmentSite>,
    user: Option<&User>,
) -> laravel::Result<Environment> {
    let mut attempts = 0;

    loop {
        let redis_first = free_redis_block(server).await?;

        let created = create!(Environment {
            name,
            active_name: name,
            server: &server.name,
            status: EnvironmentStatus::Creating,
            sites: &sites,
            redis_first,
            user_id: user.map(|user| user.id),
        })
        .await;

        match created {
            Ok(environment) => return Ok(environment),
            Err(error) if attempts < 3 => {
                tracing::warn!(%error, "retrying an environment insert that clashed");
                attempts += 1;
            }
            Err(error) => return Err(error),
        }
    }
}

async fn free_redis_block(server: &Server) -> laravel::Result<Option<u32>> {
    let Some(redis) = &server.redis else {
        return Ok(None);
    };

    let taken: Vec<Option<u32>> = Environment::query()
        .filter(Environment::server.eq(&server.name) & Environment::redis_first.is_not_null())
        .pluck(Environment::redis_first)
        .await?;
    let size = redis.variables.len() as u32;

    (redis.first..=redis.last)
        .step_by(size as usize)
        .take_while(|first| first + size - 1 <= redis.last)
        .find(|first| !taken.contains(&Some(*first)))
        .map(Some)
        .ok_or_else(|| {
            refused(&format!(
                "{} has no Redis databases left for another environment. Delete one first.",
                server.name
            ))
        })
}

async fn start<W, F>(
    mut environment: Environment,
    status: EnvironmentStatus,
    user: Option<&User>,
    workflow: F,
) -> laravel::Result<()>
where
    W: Workflow,
    F: FnOnce(u64) -> PendingStart<W>,
{
    let started = workflow(environment.id)
        .unique(unique_key(&environment))
        .attribute("environment", environment.name.clone())
        .attribute("environment_id", environment.id.to_string())
        .attribute("by", performer(user))
        .await?;

    let Started::New(run_id) = started else {
        return Err(already_busy());
    };

    update!(environment {
        status,
        run_id: Some(run_id),
        failure: None,
    })
    .await?;

    Ok(())
}

fn ensure_idle(environment: &Environment) -> laravel::Result<()> {
    if environment.status.is_busy() {
        return Err(already_busy());
    }

    if !environment.is_active() {
        return Err(refused("This environment has been deleted."));
    }

    Ok(())
}

fn ensure_database_driver(environment: &Environment, action: &'static str) -> laravel::Result<()> {
    let server = server(environment)?;

    if !crate::support::database::for_server(&server)?.supports_save_points() {
        return Err(refused(&format!("This server's database can't {action}.")));
    }

    Ok(())
}

fn unique_key(environment: &Environment) -> String {
    format!("environments.{}", environment.id)
}

fn performer(user: Option<&User>) -> String {
    user.map_or_else(|| "command line".to_owned(), |user| user.login.clone())
}

fn already_busy() -> laravel::Error {
    refused("Something is already happening to this environment. Wait for it to finish.")
}

fn refused(message: &str) -> laravel::Error {
    let mut errors = InvalidInput::new();
    errors.add("environment", message.to_owned());

    errors.into()
}
