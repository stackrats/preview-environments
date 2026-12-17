use laravel::queue::Queueable;
use laravel::workflow::{Run, workflow};

use crate::actions::{environments, provisioning};
use crate::models::EnvironmentStatus;

#[derive(Queueable)]
pub struct SaveEnvironment {
    pub environment_id: u64,
    pub point: String,
    pub label: String,
    pub user_id: Option<u64>,
}

#[workflow(name = "environments.save")]
impl SaveEnvironment {
    async fn handle(self, run: &Run) -> laravel::Result<()> {
        let plan = run
            .step("Plan the save", provisioning::plan(self.environment_id))
            .await?;

        run.step("Save the database", provisioning::save_database(&plan, &self.point))
            .await?;

        run.step(
            "Record the save point",
            provisioning::record_save_point(&plan, &self.point, &self.label, self.user_id),
        )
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
