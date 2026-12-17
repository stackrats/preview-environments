use laravel::crypt::{Cipher, Encrypter};
use laravel::model::update;
use laravel::time::{Span, ToSpan};
use laravel::workflow;
use serde::{Deserialize, Serialize};

use crate::config::preview::{self, Server};
use crate::models::{Environment, EnvironmentSite, EnvironmentStatus, SavePoint, own_users};
use crate::support::database::{self, DatabaseDriver};
use crate::support::hosting::{
    self, DeploymentStatus, Hosting, Integrations, NewSite, SiteStatus, UserRemoval, UserRemovalProgress,
};
use crate::support::{env_file, source_control};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Plan {
    pub environment_id: u64,
    pub name: String,
    pub server: String,
    pub redis_first: Option<u32>,
    pub sites: Vec<EnvironmentSite>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TemplateSite {
    pub key: String,
    pub domain: String,
    pub user: String,
}

#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct StillWorking(String);

#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct Stopped(String);

impl Plan {
    pub fn uses_database(&self) -> bool {
        self.sites.iter().any(|site| site.database)
    }

    pub fn own_users(&self) -> Vec<String> {
        own_users(&self.sites)
    }

    fn site(&self, key: &str) -> laravel::Result<&EnvironmentSite> {
        self.sites
            .iter()
            .find(|site| site.key == key)
            .ok_or_else(|| stopped(format!("the environment has no {key} site")))
    }

    pub fn site_id(&self, key: &str) -> laravel::Result<String> {
        self.sites
            .iter()
            .find(|site| site.key == key)
            .and_then(|site| site.site_id.clone())
            .ok_or_else(|| stopped(format!("the {key} site hasn't been created yet")))
    }

    fn server(&self) -> laravel::Result<Server> {
        let preview = preview::preview()?;

        preview
            .server(&self.server)
            .cloned()
            .ok_or_else(|| stopped(format!("the server `{}` isn't in the config any more", self.server)))
    }

    fn hosting(&self) -> laravel::Result<Box<dyn Hosting>> {
        hosting::for_server(&self.server()?)
    }

    fn database(&self) -> laravel::Result<Box<dyn DatabaseDriver>> {
        database::for_server(&self.server()?)
    }
}

pub async fn plan(environment_id: u64) -> laravel::Result<Plan> {
    let environment = Environment::find_or_fail(environment_id).await?;

    Ok(Plan {
        environment_id,
        name: environment.name.clone(),
        server: environment.server.clone(),
        redis_first: environment.redis_first,
        sites: environment.sites.to_vec(),
    })
}

pub async fn read_templates(plan: &Plan) -> laravel::Result<Vec<TemplateSite>> {
    let hosting = plan.hosting()?;
    let mut templates = Vec::new();

    for site in &plan.sites {
        let template = hosting.template(&site.template_id).await?;

        templates.push(TemplateSite {
            key: site.key.clone(),
            domain: template.domain,
            user: template.user,
        });
    }

    Ok(templates)
}

pub async fn create_branch(site: &EnvironmentSite) -> laravel::Result<()> {
    let preview = preview::preview()?;
    let account = preview.source_control(&site.source_control).ok_or_else(|| {
        stopped(format!(
            "there's no source control account called `{}`",
            site.source_control
        ))
    })?;

    source_control::for_account(account)?
        .create_branch(&site.repository, &site.branch, &site.from)
        .await
}

pub async fn create_site(plan: &Plan, site: &EnvironmentSite) -> laravel::Result<String> {
    let hosting = plan.hosting()?;

    if let Some(existing) = hosting.find_site(&site.domain).await? {
        if existing.id == site.template_id {
            return Err(stopped(format!(
                "{} is a template site, so it can't be reused",
                site.domain
            )));
        }

        return Ok(existing.id);
    }

    let template = hosting.template(&site.template_id).await?;
    let created = hosting
        .create_site(&NewSite {
            domain: site.domain.clone(),
            template,
            source_control: site.source_control_provider()?,
            repository: site.repository.clone(),
            branch: site.branch.clone(),
            isolated_user: site.isolated.then(|| site.user.clone()),
            tags: vec!["preview-environments".into(), format!("preview-{}", plan.name)],
        })
        .await?;

    Ok(created.id)
}

pub async fn wait_for_site(plan: &Plan, key: &str, site_id: &str) -> laravel::Result<()> {
    match plan.hosting()?.site(site_id).await? {
        Some(site) if site.status == SiteStatus::Ready => Ok(()),
        Some(site) if site.status == SiteStatus::Failed => Err(stopped(format!(
            "the {key} site couldn't be set up; check it on the hosting provider"
        ))),
        Some(_) => Err(still_working(
            10.seconds(),
            format!("the {key} site is still being set up"),
        )),
        None => Err(stopped(format!("the {key} site disappeared while it was being set up"))),
    }
}

pub async fn secure_site(plan: &Plan, site_id: &str) -> laravel::Result<()> {
    plan.hosting()?.request_certificate(site_id).await
}

pub async fn remember_sites(plan: &Plan, site_ids: &[(String, String)]) -> laravel::Result<()> {
    let mut environment = Environment::find_or_fail(plan.environment_id).await?;
    let mut sites = environment.sites.to_vec();

    for site in &mut sites {
        if let Some((_, id)) = site_ids.iter().find(|(key, _)| *key == site.key) {
            site.site_id = Some(id.clone());
        }
    }

    update!(environment { sites }).await?;

    Ok(())
}

pub async fn copy_database(plan: &Plan) -> laravel::Result<()> {
    let mut environment = Environment::find_or_fail(plan.environment_id).await?;

    if environment.connection.is_some() {
        return Ok(());
    }

    let connection = plan
        .database()?
        .create(&plan.name, &environment.database_users())
        .await?;

    update!(environment {
        connection: &connection
    })
    .await?;

    Ok(())
}

pub async fn wait_for_database(plan: &Plan) -> laravel::Result<()> {
    if plan.database()?.is_ready(&plan.name).await? {
        return Ok(());
    }

    Err(still_working(5.seconds(), "the database is still being set up".into()))
}

pub async fn reset_database(plan: &Plan) -> laravel::Result<()> {
    let environment = Environment::find_or_fail(plan.environment_id).await?;

    plan.database()?
        .reset(&plan.name, &environment.database_users())
        .await?;

    SavePoint::query()
        .filter(SavePoint::environment_id.eq(plan.environment_id))
        .delete()
        .await?;

    Ok(())
}

pub async fn configure(plan: &Plan, templates: &[TemplateSite], key: &str) -> laravel::Result<()> {
    let environment = Environment::find_or_fail(plan.environment_id).await?;
    let server = plan.server()?;
    let hosting = plan.hosting()?;
    let site_id = plan.site_id(key)?;
    let site = environment
        .site(key)
        .ok_or_else(|| stopped(format!("the environment has no {key} site")))?;
    let template = hosting.template(&site.template_id).await?;
    let current = hosting.env(&site_id).await?;

    let mut env = template.env.clone();
    let mut script = template.deploy_script.clone();

    for template_site in templates {
        if let Some(target) = environment.site(&template_site.key) {
            env = env_file::replace_host(&env, &template_site.domain, &target.domain);
            script = env_file::replace_host(&script, &template_site.domain, &target.domain);
        }
    }

    script = script.replace(&format!("/home/{}/", template.user), &format!("/home/{}/", site.user));

    if env_file::has(&env, "APP_URL") {
        env = env_file::set(&env, "APP_URL", &site.url);
    }

    if env_file::has(&env, "APP_KEY") {
        let key = env_file::get(&current, "APP_KEY")
            .filter(|key| !key.is_empty() && is_ours(&current, &plan.name))
            .unwrap_or_else(|| Encrypter::generate_key(Cipher::Aes256Cbc));

        env = env_file::set(&env, "APP_KEY", &key);
    }

    if site.database {
        let connection = environment
            .connection
            .as_ref()
            .ok_or_else(|| stopped("the database isn't ready yet".into()))?;

        for (name, value) in connection.variables(&site.user) {
            env = env_file::set(&env, &name, &value);
        }
    }

    if site.redis
        && let (Some(redis), Some(first)) = (&server.redis, environment.redis_first)
    {
        for (offset, name) in redis.variables.iter().enumerate() {
            env = env_file::set(&env, name, &(first + offset as u32).to_string());
        }
    }

    for (name, value) in &site.env {
        env = env_file::set(&env, name, value);
    }

    env = env_file::set(&env, "PREVIEW_ENVIRONMENT", &plan.name);

    hosting.write_env(&site_id, &env).await?;
    hosting.write_deploy_script(&site_id, &script).await?;

    Ok(())
}

pub async fn check_configured(plan: &Plan, key: &str) -> laravel::Result<()> {
    let current = plan.hosting()?.env(&plan.site_id(key)?).await?;

    if is_ours(&current, &plan.name) {
        return Ok(());
    }

    Err(still_working(
        5.seconds(),
        format!("the {key} settings are still being saved"),
    ))
}

pub async fn deploy(plan: &Plan, key: &str) -> laravel::Result<String> {
    Ok(plan.hosting()?.deploy(&plan.site_id(key)?).await?.id)
}

pub async fn wait_for_deploy(plan: &Plan, key: &str, deployment_id: &str) -> laravel::Result<()> {
    let deployment = plan.hosting()?.deployment(&plan.site_id(key)?, deployment_id).await?;

    match deployment.status {
        DeploymentStatus::Finished => Ok(()),
        DeploymentStatus::Failed => Err(stopped(format!(
            "the {key} deploy failed; open the site on the hosting provider to read its log"
        ))),
        DeploymentStatus::Running => Err(still_working(
            15.seconds(),
            format!("the {key} site is still deploying"),
        )),
    }
}

pub async fn save_database(plan: &Plan, point: &str) -> laravel::Result<()> {
    plan.database()?.save(&plan.name, point).await
}

pub async fn record_save_point(plan: &Plan, point: &str, label: &str, user_id: Option<u64>) -> laravel::Result<()> {
    let exists = SavePoint::query()
        .filter(SavePoint::environment_id.eq(plan.environment_id) & SavePoint::name.eq(point))
        .exists()
        .await?;

    if !exists {
        laravel::model::create!(SavePoint {
            environment_id: plan.environment_id,
            name: point,
            label,
            user_id,
        })
        .await?;
    }

    Ok(())
}

pub async fn restore_database(plan: &Plan, save_point_id: u64) -> laravel::Result<()> {
    let Some(save_point) = SavePoint::find(save_point_id).await? else {
        return Err(stopped("that save point no longer exists".into()));
    };

    plan.database()?.restore(&plan.name, &save_point.name).await?;

    SavePoint::query()
        .filter(SavePoint::environment_id.eq(plan.environment_id) & SavePoint::id.gt(save_point.id))
        .delete()
        .await?;

    Ok(())
}

pub async fn start_background_work(plan: &Plan, key: &str) -> laravel::Result<Integrations> {
    let hosting = plan.hosting()?;
    let site = plan.site(key)?;
    let template = hosting.integrations(&site.template_id).await?;
    let wanted = Integrations {
        horizon: site.horizon.unwrap_or(template.horizon),
        scheduler: site.scheduler.unwrap_or(template.scheduler),
    };

    hosting.set_integrations(&plan.site_id(key)?, wanted).await?;

    Ok(wanted)
}

pub async fn stop_background_work(plan: &Plan, site_id: &str) -> laravel::Result<()> {
    plan.hosting()?.set_integrations(site_id, Integrations::default()).await
}

pub async fn wait_for_background_work(
    plan: &Plan,
    key: &str,
    site_id: &str,
    wanted: Integrations,
) -> laravel::Result<()> {
    if plan.hosting()?.integrations(site_id).await? == wanted {
        return Ok(());
    }

    let doing = if wanted == Integrations::default() {
        "stopping"
    } else {
        "starting"
    };

    Err(still_working(
        5.seconds(),
        format!("the {key} site's background work is still {doing}"),
    ))
}

pub async fn find_own_site(plan: &Plan, site: &EnvironmentSite) -> laravel::Result<Option<String>> {
    let hosting = plan.hosting()?;
    let server = plan.server()?;

    let found = match &site.site_id {
        Some(id) => hosting.site(id).await?,
        None => hosting.find_site(&site.domain).await?,
    };

    let Some(found) = found else {
        return Ok(None);
    };

    let is_template = server.templates.values().any(|template| *template == found.id);
    let is_ours = found.domain == site.domain && (!site.isolated || found.user == site.user);

    if is_template || !is_ours {
        return Err(stopped(format!(
            "refused to delete {} because it doesn't look like this environment's {} site",
            found.domain, site.key
        )));
    }

    Ok(Some(found.id))
}

pub async fn delete_site(plan: &Plan, site_id: &str) -> laravel::Result<()> {
    plan.hosting()?.delete_site(site_id).await
}

pub async fn wait_until_gone(plan: &Plan, key: &str, site_id: &str) -> laravel::Result<()> {
    match plan.hosting()?.site(site_id).await? {
        None => Ok(()),
        Some(_) => Err(still_working(
            10.seconds(),
            format!("the {key} site is still being removed"),
        )),
    }
}

pub async fn delete_branch(plan: &Plan, site: &EnvironmentSite, force: bool) -> laravel::Result<Option<String>> {
    let preview = preview::preview()?;
    let expected = crate::support::placeholders::expand(
        &preview.branch,
        &[
            ("name".to_owned(), plan.name.clone()),
            ("site".to_owned(), site.key.clone()),
        ]
        .into(),
    );

    if site.branch != expected || site.branch == site.from {
        return Ok(Some(format!(
            "Kept the {} branch `{}` because it doesn't match the branch naming rule.",
            site.key, site.branch
        )));
    }

    let account = preview.source_control(&site.source_control).ok_or_else(|| {
        stopped(format!(
            "there's no source control account called `{}`",
            site.source_control
        ))
    })?;
    let source_control = source_control::for_account(account)?;

    let unmerged = source_control
        .unmerged_commits(&site.repository, &site.branch, &site.from)
        .await?;

    match unmerged {
        None => Ok(None),
        Some(commits) if commits > 0 && !force => Ok(Some(format!(
            "Kept the {} branch `{}` because it has {commits} commit{} that {} merged.",
            site.key,
            site.branch,
            if commits == 1 { "" } else { "s" },
            if commits == 1 { "isn't" } else { "aren't" },
        ))),
        Some(_) => {
            source_control.delete_branch(&site.repository, &site.branch).await?;

            Ok(None)
        }
    }
}

pub async fn remove_user(plan: &Plan, user: &str) -> laravel::Result<UserRemoval> {
    let server = plan.server()?;

    if user == server.user || !plan.own_users().iter().any(|own| own == user) {
        return Ok(UserRemoval::Kept("this environment didn't make it".into()));
    }

    plan.hosting()?.remove_user(user).await
}

pub async fn wait_for_user_removal(plan: &Plan, user: &str, removal_id: &str) -> laravel::Result<Option<String>> {
    match plan.hosting()?.user_removal(removal_id).await? {
        UserRemovalProgress::Removed => Ok(None),
        UserRemovalProgress::Kept(reason) => Ok(Some(kept_user(user, &reason))),
        UserRemovalProgress::Running => Err(still_working(
            5.seconds(),
            format!("the Linux user {user} is still being removed"),
        )),
    }
}

pub fn kept_user(user: &str, reason: &str) -> String {
    format!("Kept the Linux user `{user}` because {reason}.")
}

pub async fn remove_database(plan: &Plan) -> laravel::Result<()> {
    let environment = Environment::find_or_fail(plan.environment_id).await?;

    if environment.connection.is_none() && !plan.uses_database() {
        return Ok(());
    }

    plan.database()?.destroy(&plan.name).await
}

pub async fn finish_delete(plan: &Plan, notices: &[String]) -> laravel::Result<()> {
    let mut environment = Environment::find_or_fail(plan.environment_id).await?;

    SavePoint::query()
        .filter(SavePoint::environment_id.eq(plan.environment_id))
        .delete()
        .await?;

    update!(environment {
        status: EnvironmentStatus::Deleted,
        active_name: None,
        redis_first: None,
        connection: None,
        failure: None,
        notice: (!notices.is_empty()).then(|| notices.join(" ")),
        deleted_at: laravel::now(),
    })
    .await?;

    Ok(())
}

fn is_ours(env: &str, name: &str) -> bool {
    env_file::get(env, "PREVIEW_ENVIRONMENT").as_deref() == Some(name)
}

fn still_working(after: Span, message: String) -> laravel::Error {
    workflow::retry_after(after, StillWorking(message))
}

fn stopped(message: String) -> laravel::Error {
    workflow::fatal(Stopped(message))
}

impl EnvironmentSite {
    fn source_control_provider(&self) -> laravel::Result<String> {
        let preview = preview::preview()?;

        preview
            .source_control(&self.source_control)
            .map(|account| account.provider.clone())
            .ok_or_else(|| {
                stopped(format!(
                    "there's no source control account called `{}`",
                    self.source_control
                ))
            })
    }
}
