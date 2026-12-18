use std::collections::BTreeMap;

use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use laravel::workflow::store::{EntryStatus, Kind};
use laravel::workflow::{self, RunInfo, Status};
use serde::Serialize;

use crate::actions::environments::{self, NewEnvironment, Removal};
use crate::config::preview;
use crate::models::{Environment, EnvironmentStatus, SavePoint, User};
use crate::support::{database, source_control};

#[laravel::input]
#[validate(authenticated)]
pub struct StoreEnvironment {
    #[validate(required, max_length(20))]
    pub name: String,
    pub server: Option<String>,
    #[validate(each(max_length(200)))]
    pub from: Option<BTreeMap<String, Option<String>>>,
}

#[laravel::input]
#[validate(authenticated)]
pub struct DeleteEnvironment {
    #[serde(default)]
    pub with_branches: bool,
    #[serde(default = "yes")]
    pub remove_users: bool,
}

#[derive(Serialize)]
struct Summary {
    id: u64,
    name: String,
    server: String,
    status: EnvironmentStatus,
    status_label: &'static str,
    busy: bool,
    sites: Vec<SiteLink>,
    created_by: Option<String>,
    created_at: String,
    deleted_at: Option<String>,
}

#[derive(Serialize)]
struct SiteLink {
    key: String,
    url: String,
    domain: String,
    branch: String,
    branch_url: Option<String>,
    from: String,
    database: bool,
}

#[derive(Serialize)]
struct ProgressStep {
    name: String,
    state: &'static str,
    error: Option<String>,
}

#[derive(Serialize)]
struct HistoryEntry {
    action: &'static str,
    state: &'static str,
    by: Option<String>,
    started_at: String,
    finished_at: Option<String>,
}

#[derive(Serialize)]
struct SavePointSummary {
    id: u64,
    label: String,
    created_at: String,
    created_by: Option<String>,
}

#[laravel::auth::page(home)]
pub async fn index() -> laravel::Result<Page> {
    let active = Environment::query()
        .filter(Environment::active_name.is_not_null())
        .with(Environment::user)
        .order_by(Environment::created_at.desc())
        .get()
        .await?;
    let deleted = Environment::query()
        .filter(Environment::active_name.is_null())
        .with(Environment::user)
        .order_by(Environment::created_at.desc())
        .limit(10)
        .get()
        .await?;

    Ok(inertia::render(
        "Environments/Index",
        props! {
            environments => active.iter().map(summary).collect::<Vec<_>>(),
            deleted => deleted.iter().map(summary).collect::<Vec<_>>(),
            problems => problems(),
        },
    ))
}

pub async fn create() -> laravel::Result<Response> {
    let Ok(preview) = preview::preview() else {
        return Ok(settings_need_fixing().into_response());
    };
    let mut servers = Vec::new();

    for server in &preview.servers {
        let active = Environment::query()
            .filter(Environment::server.eq(&server.name) & Environment::active_name.is_not_null())
            .count()
            .await?;

        servers.push(serde_json::json!({
            "name": server.name,
            "domain": server.domain,
            "used": active,
            "capacity": server.max_environments,
        }));
    }

    let sites: Vec<_> = preview
        .sites
        .iter()
        .map(|site| {
            serde_json::json!({
                "key": site.key,
                "repository": site.repository,
                "from": site.from,
            })
        })
        .collect();

    Ok(inertia::render(
        "Environments/Create",
        props! {
            servers,
            sites,
            default_server => preview.default_server.clone(),
            branch => preview.branch.clone(),
        },
    )
    .into_response())
}

pub async fn store(
    Authenticated(user): Authenticated<User>,
    Valid(form): Valid<StoreEnvironment>,
) -> laravel::Result<Redirect> {
    if preview::preview().is_err() {
        return Ok(settings_need_fixing());
    }

    let from = form
        .from
        .unwrap_or_default()
        .into_iter()
        .filter_map(|(site, branch)| Some((site, branch?.trim().to_owned())))
        .filter(|(_, branch)| !branch.is_empty())
        .collect::<BTreeMap<_, _>>();

    for (site, branch) in &from {
        if !source_control::is_safe_ref(branch) {
            laravel::validation::invalid!(format!("from.{site}") => "That isn't a valid branch name.");
        }
    }

    let environment = environments::create(
        NewEnvironment {
            name: form.name.trim().to_lowercase(),
            server: form.server.filter(|server| !server.is_empty()),
            from,
        },
        Some(&user),
    )
    .await?;

    Ok(redirect!(show, &environment))
}

pub async fn show(environment: Environment) -> laravel::Result<Page> {
    let environment = Environment::query()
        .filter(Environment::id.eq(environment.id))
        .with(Environment::user)
        .first_or_fail()
        .await?;
    let save_points = environment
        .save_points()
        .with(SavePoint::user)
        .order_by(SavePoint::created_at.desc())
        .get()
        .await?;

    let run = match environment.run_id {
        Some(run_id) => workflow::find(run_id).await?,
        None => None,
    };
    let history = workflow::runs()
        .attribute("environment_id", environment.id.to_string())
        .limit(20)
        .await?;

    let supports_save_points = environments::server(&environment)
        .ok()
        .and_then(|server| database::for_server(&server).ok())
        .is_some_and(|driver| driver.supports_save_points());

    Ok(inertia::render(
        "Environments/Show",
        props! {
            environment => summary(&environment),
            failure => environment.failure.clone(),
            notice => environment.notice.clone(),
            own_users => environment.own_users(),
            supports_save_points,
            progress => run.as_ref().map(progress).unwrap_or_default(),
            save_points => save_points.iter().map(|point| SavePointSummary {
                id: point.id,
                label: point.label.clone(),
                created_at: point.created_at.to_string(),
                created_by: point.user.as_ref().map(|user| user.login.clone()),
            }).collect::<Vec<_>>(),
            history => history.iter().map(|run| HistoryEntry {
                action: action(&run.workflow),
                state: state(run.status),
                by: run.attributes.get("by").cloned(),
                started_at: run.created_at.to_string(),
                finished_at: run.finished_at.map(|at| at.to_string()),
            }).collect::<Vec<_>>(),
        },
    ))
}

pub async fn destroy(
    Authenticated(user): Authenticated<User>,
    environment: Environment,
    Valid(form): Valid<DeleteEnvironment>,
) -> laravel::Result<Redirect> {
    environments::delete(
        environment.clone(),
        Removal {
            branches: form.with_branches,
            users: form.remove_users,
        },
        Some(&user),
    )
    .await?;

    Ok(redirect!(show, &environment).with("status", "Deleting the environment."))
}

fn summary(environment: &Environment) -> Summary {
    let preview = preview::preview().ok();

    Summary {
        id: environment.id,
        name: environment.name.clone(),
        server: environment.server.clone(),
        status: environment.status,
        status_label: environment.status.label(),
        busy: environment.status.is_busy(),
        sites: environment
            .sites
            .iter()
            .map(|site| SiteLink {
                key: site.key.clone(),
                url: site.url.clone(),
                domain: site.domain.clone(),
                branch: site.branch.clone(),
                branch_url: preview
                    .as_ref()
                    .and_then(|preview| preview.source_control(&site.source_control).cloned())
                    .and_then(|account| source_control::for_account(&account).ok())
                    .map(|provider| provider.branch_url(&site.repository, &site.branch)),
                from: site.from.clone(),
                database: site.database,
            })
            .collect(),
        created_by: environment.user.as_ref().map(|user| user.login.clone()),
        created_at: environment.created_at.to_string(),
        deleted_at: environment.deleted_at.map(|at| at.to_string()),
    }
}

fn progress(run: &RunInfo) -> Vec<ProgressStep> {
    run.steps()
        .iter()
        .filter(|step| step.kind() == Kind::Step && !is_internal(step.name()))
        .map(|step| ProgressStep {
            name: step.name().to_owned(),
            state: match step.status() {
                EntryStatus::Completed => "done",
                EntryStatus::Failed => "failed",
                _ if step.tries() > 1 || step.wake_at().is_some() => "waiting",
                _ => "working",
            },
            error: (step.status() == EntryStatus::Failed)
                .then(|| step.error().map(str::to_owned))
                .flatten(),
        })
        .collect()
}

fn is_internal(name: &str) -> bool {
    name.starts_with("Plan ") || name == "Remember the sites" || name == "Read the template sites"
}

fn action(workflow: &str) -> &'static str {
    match workflow {
        "environments.create" => "Set up",
        "environments.reset" => "Reset the database",
        "environments.redeploy" => "Redeployed",
        "environments.save" => "Saved the database",
        "environments.restore" => "Restored a save point",
        "environments.delete" => "Deleted",
        _ => "Changed",
    }
}

fn state(status: Status) -> &'static str {
    match status {
        Status::Completed => "done",
        Status::Failed => "failed",
        Status::Cancelled => "stopped",
        _ => "working",
    }
}

fn settings_need_fixing() -> Redirect {
    redirect!(index).with("status", "The settings need fixing before environments can be created.")
}

pub fn problems() -> Vec<String> {
    match preview::preview() {
        Ok(_) => Vec::new(),
        Err(problems) => problems.0.to_vec(),
    }
}

fn yes() -> bool {
    true
}
