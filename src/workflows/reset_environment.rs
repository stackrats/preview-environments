use laravel::queue::Queueable;
use laravel::time::ToSpan;
use laravel::workflow::{Run, workflow};

use super::deploy_sites;
use crate::actions::{environments, provisioning};
use crate::models::EnvironmentStatus;

#[derive(Queueable)]
pub struct ResetEnvironment {
    pub environment_id: u64,
}

#[workflow(name = "environments.reset")]
impl ResetEnvironment {
    async fn handle(self, run: &Run) -> laravel::Result<()> {
        let plan = run
            .step("Plan the reset", provisioning::plan(self.environment_id))
            .await?;

        run.step("Reset the database", provisioning::reset_database(&plan))
            .timeout(10.minutes())
            .await?;

        let keys = plan
            .sites
            .iter()
            .filter(|site| site.database)
            .map(|site| site.key.clone())
            .collect();

        deploy_sites(run, &plan, None, keys).await?;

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
