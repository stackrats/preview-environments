use laravel::task;
use laravel::time::ToSpan;
use laravel::workflow::Run;

use crate::actions::provisioning::{self, Plan, TemplateSite};

mod create_environment;
mod delete_environment;
mod redeploy_environment;
mod reset_environment;
mod restore_environment;
mod save_environment;

pub use create_environment::CreateEnvironment;
pub use delete_environment::DeleteEnvironment;
pub use redeploy_environment::RedeployEnvironment;
pub use reset_environment::ResetEnvironment;
pub use restore_environment::RestoreEnvironment;
pub use save_environment::SaveEnvironment;

async fn deploy_sites(
    run: &Run,
    plan: &Plan,
    templates: Option<&[TemplateSite]>,
    keys: Vec<String>,
) -> laravel::Result<()> {
    task::map(keys, 8, async |key| deploy_site(run, plan, templates, &key).await).await?;

    Ok(())
}

async fn deploy_site(run: &Run, plan: &Plan, templates: Option<&[TemplateSite]>, key: &str) -> laravel::Result<()> {
    if let Some(templates) = templates {
        run.step(
            format!("Configure the {key} site"),
            provisioning::configure(plan, templates, key),
        )
        .await?;

        run.step(
            format!("Check the {key} settings"),
            provisioning::check_configured(plan, key),
        )
        .tries(60)
        .await?;
    }

    let deployment = run
        .step(format!("Deploy the {key} site"), provisioning::deploy(plan, key))
        .await?;

    run.step(
        format!("Wait for the {key} deploy"),
        provisioning::wait_for_deploy(plan, key, &deployment),
    )
    .tries(60)
    .timeout(1.minutes())
    .await?;

    if templates.is_none() {
        return Ok(());
    }

    let wanted = run
        .step(
            format!("Start the {key} background work"),
            provisioning::start_background_work(plan, key),
        )
        .await?;

    run.step(
        format!("Check the {key} background work"),
        provisioning::wait_for_background_work(plan, key, &plan.site_id(key)?, wanted),
    )
    .tries(60)
    .await
}
