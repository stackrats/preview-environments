use laravel::queue::Queueable;
use laravel::time::ToSpan;
use laravel::workflow::{Run, workflow};

use crate::actions::{environments, provisioning};
use crate::models::EnvironmentStatus;

#[derive(Queueable)]
pub struct RestoreEnvironment {
    pub environment_id: u64,
    pub save_point_id: u64,
}

#[workflow(name = "environments.restore")]
impl RestoreEnvironment {
    async fn handle(self, run: &Run) -> laravel::Result<()> {
        let plan = run
            .step("Plan the restore", provisioning::plan(self.environment_id))
            .await?;

        run.step(
            "Restore the database",
            provisioning::restore_database(&plan, self.save_point_id),
        )
        .timeout(10.minutes())
        .await?;

        run.step(
            "Finish",
            environments::mark(self.environment_id, EnvironmentStatus::Ready),
        )
        .await
    }

    async fn failed(self, error: &laravel::Error) -> laravel::Result<()> {
        environments::mark_failed(self.environment_id, error).await
    }
}
