use laravel::queue::{Attempt, Queueable, job};

use crate::actions::refreshes;

#[derive(Queueable)]
pub struct RefreshGoldenCopy {
    pub refresh_id: u64,
}

#[job(
    name = "refreshes.golden_copy",
    queue = "refreshes",
    tries = 2,
    backoff = 5.minutes(),
    timeout = 12.hours(),
)]
impl RefreshGoldenCopy {
    pub async fn handle(self, attempt: &Attempt) -> laravel::Result<()> {
        match refreshes::run(self.refresh_id).await {
            Err(error) if refreshes::is_final(&error) => {
                attempt.fail(error);

                Ok(())
            }
            outcome => outcome,
        }
    }

    pub async fn failed(self, error: &laravel::Error) -> laravel::Result<()> {
        refreshes::mark_failed(self.refresh_id, error).await
    }
}
