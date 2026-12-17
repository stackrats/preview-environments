use laravel::inertia::{self, Page, props};
use serde_json::json;

use crate::actions::refreshes;
use crate::config::preview::{self, Server};
use crate::http::handlers::environments::problems;
use crate::models::{Environment, Refresh};
use crate::support::refresh::Refresher;

pub async fn index() -> laravel::Result<Page> {
    let Ok(preview) = preview::preview() else {
        return Ok(inertia::render(
            "Servers/Index",
            props! { servers => Vec::<serde_json::Value>::new(), sites => Vec::<serde_json::Value>::new(), problems => problems() },
        ));
    };

    let mut servers = Vec::new();

    for server in &preview.servers {
        let used = Environment::query()
            .filter(Environment::server.eq(&server.name) & Environment::active_name.is_not_null())
            .count()
            .await?;

        servers.push(json!({
            "name": server.name,
            "provider": server.provider,
            "domain": server.domain,
            "used": used,
            "capacity": server.max_environments,
            "database": server.database.driver,
            "engine": server.database.engine,
            "lets_encrypt": server.lets_encrypt,
            "is_default": server.name == preview.default_server,
            "golden_copy": golden_copy(server).await?,
        }));
    }

    let sites: Vec<_> = preview
        .sites
        .iter()
        .map(|site| {
            json!({
                "key": site.key,
                "repository": site.repository,
                "from": site.from,
                "subdomain": site.subdomain,
                "database": site.database,
                "redis": site.redis,
                "isolated": site.isolated_user.is_some(),
            })
        })
        .collect();

    Ok(inertia::render(
        "Servers/Index",
        props! { servers, sites, branch => preview.branch.clone(), problems => Vec::<String>::new() },
    ))
}

async fn golden_copy(server: &Server) -> laravel::Result<serde_json::Value> {
    let Ok(refresher) = Refresher::for_server(server) else {
        return Ok(serde_json::Value::Null);
    };

    let settings = refresher.settings();
    let latest = refreshes::latest(&server.name).await?;

    Ok(json!({
        "schedule": settings.at.as_ref().map(|at| format!("Every night at {at} ({})", settings.timezone)),
        "cleaned": match (&settings.clean_on, settings.already_clean) {
            (_, true) => "Already clean when it's loaded".to_owned(),
            (Some(host), false) => format!("Cleaned on {host}"),
            (None, false) => "Cleaned on this server, in a private database the sites can't reach".to_owned(),
        },
        "latest": latest.as_ref().map(summary),
    }))
}

fn summary(refresh: &Refresh) -> serde_json::Value {
    json!({
        "status": refresh.status,
        "step": refresh.step,
        "snapshot": refresh.snapshot,
        "failure": refresh.failure,
        "started_at": refresh.created_at.to_string(),
        "finished_at": refresh.finished_at.map(|at| at.to_string()),
    })
}
