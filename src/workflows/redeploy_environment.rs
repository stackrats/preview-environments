use laravel::queue::Queueable;
use laravel::workflow::{Run, workflow};

use super::deploy_sites;
use crate::actions::{environments, provisioning};
use crate::models::EnvironmentStatus;

#[derive(Queueable)]
pub struct RedeployEnvironment {
    pub environment_id: u64,
}

#[workflow(name = "environments.redeploy")]
impl RedeployEnvironment {
    async fn handle(self, run: &Run) -> laravel::Result<()> {
        let plan = run
            .step("Plan the deploys", provisioning::plan(self.environment_id))
            .await?;
        let templates = run
            .step("Read the template sites", provisioning::read_templates(&plan))
            .await?;
        let keys = plan.sites.iter().map(|site| site.key.clone()).collect();

        deploy_sites(run, &plan, Some(&templates), keys).await?;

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
