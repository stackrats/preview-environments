use laravel::model::{create, update};
use laravel::time::ToSpan;
use laravel::validation::InvalidInput;

use crate::config::preview::{self, Server};
use crate::jobs::RefreshGoldenCopy;
use crate::models::{Refresh, RefreshStatus, User};
use crate::support::refresh::Refresher;
use crate::support::{cleaning, database};

#[derive(Debug, thiserror::Error)]
#[error("the backup wasn't cleaned, because:\n  - {}", .0.join("\n  - "))]
pub struct NotCleanable(pub Vec<String>);

#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct Stopped(String);

pub async fn start(server: &str, user: Option<&User>) -> laravel::Result<Refresh> {
    let preview = preview::preview()?;

    let Some(found) = preview.server(server) else {
        return Err(refused(format!("There's no lab server called {server}.")));
    };

    if let Err(reason) = Refresher::for_server(found) {
        return Err(refused(format!("{server}'s golden copy can't be refreshed: {reason}.")));
    }

    if is_running(server).await? {
        return Err(refused(format!("{server}'s golden copy is already being refreshed.")));
    }

    let refresh = create!(Refresh {
        server,
        status: RefreshStatus::Running,
        user_id: user.map(|user| user.id),
    })
    .await?;

    RefreshGoldenCopy { refresh_id: refresh.id }.dispatch().await?;

    Ok(refresh)
}

pub async fn start_due() -> laravel::Result<()> {
    let Ok(preview) = preview::preview() else {
        return Ok(());
    };

    for server in &preview.servers {
        let Ok(refresher) = Refresher::for_server(server) else {
            continue;
        };

        if refresher.settings().is_due()?
            && let Err(error) = start(&server.name, None).await
        {
            tracing::warn!(server = server.name, %error, "the nightly golden copy refresh didn't start");
        }
    }

    Ok(())
}

pub async fn latest(server: &str) -> laravel::Result<Option<Refresh>> {
    Refresh::query()
        .filter(Refresh::server.eq(server))
        .order_by(Refresh::id.desc())
        .first()
        .await
}

pub async fn run(refresh_id: u64) -> laravel::Result<()> {
    let mut refresh = Refresh::find_or_fail(refresh_id).await?;
    let refresher = refresher(&refresh.server)?;

    if refresher.cleans() {
        reached(&mut refresh, "Opening the cleaning room").await?;
        refresher.open_room().await?;

        reached(&mut refresh, "Loading the latest backup").await?;
        refresher.load_backup_into_room().await?;

        reached(&mut refresh, "Cleaning the copy").await?;
        clean(&refresher).await?;

        reached(&mut refresh, "Copying the cleaned data").await?;
        refresher.open_golden().await?;
        refresher.copy_into_golden().await?;
        refresher.close_room().await?;
    } else {
        reached(&mut refresh, "Loading the backup").await?;
        refresher.open_golden().await?;
        refresher.load_backup_into_golden().await?;
    }

    reached(&mut refresh, "Saving the golden copy").await?;
    let snapshot = refresher.save_golden().await?;

    if let Err(error) = prune(&refresh.server).await {
        tracing::warn!(server = refresh.server, %error, "old golden copies couldn't be removed after a refresh");
    }

    finish(refresh_id, &snapshot).await
}

pub fn is_final(error: &laravel::Error) -> bool {
    error.is::<NotCleanable>() || error.is::<Stopped>()
}

async fn reached(refresh: &mut Refresh, step: &str) -> laravel::Result<()> {
    update!(refresh {
        step: Some(step.to_owned())
    })
    .await?;

    Ok(())
}

async fn clean(refresher: &Refresher) -> laravel::Result<()> {
    let preview = preview::preview()?;
    let columns = refresher.columns().await?;

    if columns.is_empty() {
        return Err(Stopped("the backup had no tables in it".into()).into());
    }

    let mut problems = preview.cleaning.problems(&columns);
    problems.extend(cleaning::trigger_problems(&refresher.triggers().await?));
    problems.extend(preview.cleaning.foreign_key_problems(&refresher.foreign_keys().await?));

    if !problems.is_empty() {
        return Err(NotCleanable(problems).into());
    }

    refresher
        .clean(&preview.cleaning.statements(&columns, refresher.engine()))
        .await
        .map_err(|error| Stopped(error.to_string()).into())
}

async fn prune(server: &str) -> laravel::Result<Vec<String>> {
    database::for_server(&server_config(server)?)?.prune().await
}

async fn finish(refresh_id: u64, snapshot: &str) -> laravel::Result<()> {
    let mut refresh = Refresh::find_or_fail(refresh_id).await?;

    update!(refresh {
        status: RefreshStatus::Finished,
        step: None,
        snapshot: Some(snapshot.to_owned()),
        failure: None,
        finished_at: Some(laravel::now()),
    })
    .await?;

    Ok(())
}

pub async fn mark_failed(refresh_id: u64, error: &laravel::Error) -> laravel::Result<()> {
    let Some(mut refresh) = Refresh::find(refresh_id).await? else {
        return Ok(());
    };

    if let Ok(refresher) = refresher(&refresh.server) {
        if refresher.cleans()
            && let Err(error) = refresher.close_room().await
        {
            tracing::error!(server = refresh.server, %error, "the cleaning room couldn't be closed after a failed refresh");
        }

        if let Err(error) = refresher.abort_golden().await {
            tracing::error!(server = refresh.server, %error, "the golden copy couldn't be put back after a failed refresh");
        }
    }

    update!(refresh {
        status: RefreshStatus::Failed,
        step: None,
        failure: Some(error.to_string()),
        finished_at: Some(laravel::now()),
    })
    .await?;

    Ok(())
}

async fn is_running(server: &str) -> laravel::Result<bool> {
    let abandoned = laravel::now().timestamp() - 26.hours();

    Refresh::query()
        .filter(
            Refresh::server.eq(server) & Refresh::status.eq(RefreshStatus::Running) & Refresh::created_at.gt(abandoned),
        )
        .exists()
        .await
}

fn server_config(server: &str) -> laravel::Result<Server> {
    preview::preview()?
        .server(server)
        .cloned()
        .ok_or_else(|| Stopped(format!("the server `{server}` isn't in the config any more")).into())
}

fn refresher(server: &str) -> laravel::Result<Refresher> {
    Refresher::for_server(&server_config(server)?).map_err(|reason| Stopped(reason).into())
}

fn refused(message: String) -> laravel::Error {
    let mut errors = InvalidInput::new();
    errors.add("server", message);

    errors.into()
}
