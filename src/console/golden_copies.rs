use laravel::console::{Console, command};
use laravel::task;
use laravel::time::ToSpan;

use super::environments::refused;
use crate::actions::refreshes;
use crate::config::preview;
use crate::models::{Refresh, RefreshStatus};

/// Load a fresh, cleaned copy of production into a server's golden copy.
#[command("preview:refresh")]
pub async fn refresh(
    /// The lab server, if not the default.
    server: Option<String>,
    /// Wait until it's finished.
    #[arg(long)]
    wait: bool,
    console: &mut Console,
) -> laravel::Result<u8> {
    let server = match server {
        Some(server) => server,
        None => preview::preview()?.default_server.clone(),
    };

    let refresh = match refreshes::start(&server, None).await {
        Ok(refresh) => refresh,
        Err(error) => return refused(console, error),
    };

    console.success(format!("Refreshing {server}'s golden copy."));

    if !wait {
        console.info("Follow along on the Lab servers screen.");

        return Ok(0);
    }

    loop {
        let current = Refresh::find_or_fail(refresh.id).await?;

        match current.status {
            RefreshStatus::Running => task::sleep(5.seconds()).await,
            RefreshStatus::Finished => {
                console.success(format!(
                    "Saved {}. New environments and resets use it from now on.",
                    current.snapshot.unwrap_or_default()
                ));

                return Ok(0);
            }
            RefreshStatus::Failed => {
                console.error(current.failure.unwrap_or_else(|| "Something went wrong.".into()));

                return Ok(1);
            }
        }
    }
}
