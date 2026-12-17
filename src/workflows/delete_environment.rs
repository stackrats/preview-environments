use laravel::queue::Queueable;
use laravel::task;
use laravel::time::ToSpan;
use laravel::workflow::{Run, workflow};

use crate::actions::environments;
use crate::actions::provisioning::{self, Plan};
use crate::models::EnvironmentSite;
use crate::support::hosting::{Integrations, UserRemoval};

#[derive(Queueable)]
pub struct DeleteEnvironment {
    pub environment_id: u64,
    pub with_branches: bool,
    pub remove_users: bool,
}

#[workflow(name = "environments.delete")]
impl DeleteEnvironment {
    async fn handle(self, run: &Run) -> laravel::Result<()> {
        let plan = run
            .step("Plan the clean-up", provisioning::plan(self.environment_id))
            .await?;

        let (user_notices, branch_notices) = task::try_join!(
            remove_sites_and_users(run, &plan, self.remove_users),
            task::map(plan.sites.clone(), 8, async |site| {
                run.step(
                    format!("Delete the {} branch", site.key),
                    provisioning::delete_branch(&plan, &site, self.with_branches),
                )
                .await
            }),
        )?;

        run.step("Remove the database", provisioning::remove_database(&plan))
            .timeout(10.minutes())
            .await?;

        let notices: Vec<String> = branch_notices.into_iter().chain(user_notices).flatten().collect();

        run.step("Finish", provisioning::finish_delete(&plan, &notices)).await
    }

    async fn failed(self, error: &laravel::Error) -> laravel::Result<()> {
        environments::mark_delete_failed(self.environment_id, error).await
    }
}

async fn remove_sites_and_users(run: &Run, plan: &Plan, remove_users: bool) -> laravel::Result<Vec<Option<String>>> {
    task::map(plan.sites.clone(), 8, async |site| remove_site(run, plan, site).await).await?;

    if !remove_users {
        return Ok(Vec::new());
    }

    task::map(plan.own_users(), 4, async |user| remove_user(run, plan, user).await).await
}

async fn remove_site(run: &Run, plan: &Plan, site: EnvironmentSite) -> laravel::Result<()> {
    let key = &site.key;

    let found = run
        .step(format!("Find the {key} site"), provisioning::find_own_site(plan, &site))
        .await?;

    let Some(site_id) = found else {
        return Ok(());
    };

    run.step(
        format!("Stop the {key} background work"),
        provisioning::stop_background_work(plan, &site_id),
    )
    .await?;

    run.step(
        format!("Wait for the {key} background work to stop"),
        provisioning::wait_for_background_work(plan, key, &site_id, Integrations::default()),
    )
    .tries(60)
    .await?;

    run.step(
        format!("Delete the {key} site"),
        provisioning::delete_site(plan, &site_id),
    )
    .await?;

    run.step(
        format!("Wait for the {key} site to go"),
        provisioning::wait_until_gone(plan, key, &site_id),
    )
    .tries(60)
    .await
}

async fn remove_user(run: &Run, plan: &Plan, user: String) -> laravel::Result<Option<String>> {
    let removal = run
        .step(
            format!("Remove the Linux user {user}"),
            provisioning::remove_user(plan, &user),
        )
        .await?;

    match removal {
        UserRemoval::Kept(reason) => Ok(Some(provisioning::kept_user(&user, &reason))),
        UserRemoval::Started(removal_id) => {
            run.step(
                format!("Wait for the Linux user {user} to go"),
                provisioning::wait_for_user_removal(plan, &user, &removal_id),
            )
            .tries(60)
            .await
        }
    }
}
