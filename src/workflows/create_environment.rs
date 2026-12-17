use laravel::queue::Queueable;
use laravel::task;
use laravel::time::ToSpan;
use laravel::workflow::{Run, workflow};

use super::deploy_sites;
use crate::actions::environments;
use crate::actions::provisioning::{self, Plan};
use crate::models::{EnvironmentSite, EnvironmentStatus};

#[derive(Queueable)]
pub struct CreateEnvironment {
    pub environment_id: u64,
}

#[workflow(name = "environments.create")]
impl CreateEnvironment {
    async fn handle(self, run: &Run) -> laravel::Result<()> {
        let plan = run
            .step("Plan the environment", provisioning::plan(self.environment_id))
            .await?;
        let templates = run
            .step("Read the template sites", provisioning::read_templates(&plan))
            .await?;

        let (site_ids, ()) = task::try_join!(
            task::map(plan.sites.clone(), 8, async |site| prepare_site(run, &plan, site).await),
            prepare_database(run, &plan),
        )?;

        run.step("Remember the sites", provisioning::remember_sites(&plan, &site_ids))
            .await?;

        let plan = run
            .step("Plan the deploys", provisioning::plan(self.environment_id))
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

async fn prepare_site(run: &Run, plan: &Plan, site: EnvironmentSite) -> laravel::Result<(String, String)> {
    let key = &site.key;

    run.step(format!("Create the {key} branch"), provisioning::create_branch(&site))
        .await?;

    let site_id = run
        .step(format!("Create the {key} site"), provisioning::create_site(plan, &site))
        .await?;

    run.step(
        format!("Wait for the {key} site"),
        provisioning::wait_for_site(plan, key, &site_id),
    )
    .tries(180)
    .await?;

    if site.lets_encrypt {
        run.step(
            format!("Secure the {key} site"),
            provisioning::secure_site(plan, &site_id),
        )
        .await?;
    }

    Ok((key.clone(), site_id))
}

async fn prepare_database(run: &Run, plan: &Plan) -> laravel::Result<()> {
    if !plan.uses_database() {
        return Ok(());
    }

    run.step("Copy the database", provisioning::copy_database(plan))
        .timeout(10.minutes())
        .await?;

    run.step("Wait for the database", provisioning::wait_for_database(plan))
        .tries(120)
        .await
}
