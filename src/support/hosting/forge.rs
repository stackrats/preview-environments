use async_trait::async_trait;
use laravel::http::client::{self, PendingRequest, Response};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{
    DatabaseStatus, Deployment, DeploymentStatus, Hosting, Integrations, NewDatabase, NewSite, Site, SiteStatus,
    Template, UserRemoval, UserRemovalProgress,
};
use crate::config::preview::Server;
use crate::support::responses::checked;

pub struct Forge {
    api_url: String,
    token: String,
    organization: String,
    server: String,
    server_id: u64,
    domain_mode: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ForgeSettings {
    token: String,
    organization: String,
    server: u64,
    #[serde(default = "default_api_url")]
    api_url: String,
    #[serde(default = "default_domain_mode")]
    domain_mode: String,
}

#[derive(Deserialize)]
struct Document<T> {
    data: Resource<T>,
}

#[derive(Deserialize)]
struct Collection<T> {
    data: Vec<Resource<T>>,
}

#[derive(Deserialize)]
struct Page<T> {
    data: Vec<Resource<T>>,
    #[serde(default)]
    meta: Option<PageMeta>,
}

#[derive(Deserialize)]
struct PageMeta {
    #[serde(default)]
    next_cursor: Option<String>,
}

#[derive(Deserialize)]
struct Resource<T> {
    #[serde(deserialize_with = "id")]
    id: String,
    attributes: T,
}

#[derive(Deserialize)]
struct SiteAttributes {
    name: String,
    #[serde(default)]
    status: Option<String>,
    #[serde(default)]
    user: Option<String>,
    #[serde(default)]
    app_type: Option<String>,
    #[serde(default)]
    php_version: Option<String>,
    #[serde(default)]
    web_directory: Option<String>,
    #[serde(default)]
    root_directory: Option<String>,
    #[serde(default)]
    zero_downtime_deployments: Option<bool>,
}

#[derive(Deserialize)]
struct Content {
    #[serde(default)]
    content: Option<String>,
}

#[derive(Deserialize)]
struct Status {
    #[serde(default)]
    status: Option<String>,
}

#[derive(Deserialize)]
struct IntegrationDocument {
    data: IntegrationResource,
}

#[derive(Deserialize)]
struct IntegrationResource {
    #[serde(default)]
    attributes: IntegrationAttributes,
}

#[derive(Default, Deserialize)]
struct IntegrationAttributes {
    #[serde(default, deserialize_with = "flag")]
    enabled: bool,
}

#[derive(Deserialize)]
struct RecipeRun {
    #[serde(default)]
    status: Option<String>,
    #[serde(default)]
    output: Option<String>,
}

#[derive(Deserialize)]
struct Named {
    name: String,
    #[serde(default)]
    status: Option<String>,
}

impl Forge {
    pub fn from_server(server: &Server) -> Result<Self, String> {
        let settings: ForgeSettings = toml::Value::Table(server.options.clone())
            .try_into()
            .map_err(|error: toml::de::Error| error.message().to_owned())?;

        if settings.token.trim().is_empty() {
            return Err("`token` is empty".into());
        }

        if !matches!(settings.domain_mode.as_str(), "custom" | "on-forge") {
            return Err("`domain_mode` must be `custom` or `on-forge`".into());
        }

        Ok(Self {
            api_url: settings.api_url.trim_end_matches('/').to_owned(),
            token: settings.token,
            organization: settings.organization,
            server: settings.server.to_string(),
            server_id: settings.server,
            domain_mode: settings.domain_mode,
        })
    }

    fn api(&self) -> PendingRequest {
        client::base_url(&self.api_url).token(&self.token).accept_json()
    }

    fn parameters<'a>(&'a self, more: &[(&'a str, &'a str)]) -> Vec<(&'a str, &'a str)> {
        let mut parameters = vec![
            ("organization", self.organization.as_str()),
            ("server", self.server.as_str()),
        ];

        parameters.extend_from_slice(more);
        parameters
    }

    async fn get(&self, path: &str, more: &[(&str, &str)]) -> laravel::Result<Response> {
        let response = self.api().get(path).url_parameters(self.parameters(more)).await?;

        checked("Forge", response)
    }

    async fn get_optional(&self, path: &str, more: &[(&str, &str)]) -> laravel::Result<Option<Response>> {
        let response = self.api().get(path).url_parameters(self.parameters(more)).await?;

        if response.status() == 404 {
            return Ok(None);
        }

        checked("Forge", response).map(Some)
    }

    async fn site_attributes(&self, site_id: &str) -> laravel::Result<Option<Resource<SiteAttributes>>> {
        let Some(response) = self
            .get_optional("/orgs/{organization}/sites/{site}", &[("site", site_id)])
            .await?
        else {
            return Ok(None);
        };

        Ok(Some(response.json::<Document<SiteAttributes>>()?.data))
    }

    async fn content(&self, path: &str, site_id: &str) -> laravel::Result<String> {
        let response = self.get(path, &[("site", site_id)]).await?;

        Ok(response
            .json::<Document<Content>>()?
            .data
            .attributes
            .content
            .unwrap_or_default())
    }

    async fn site_users(&self) -> laravel::Result<Vec<String>> {
        let mut users = Vec::new();
        let mut cursor: Option<String> = None;

        for _ in 0..50 {
            let mut query = vec![("page[size]".to_owned(), "100".to_owned())];
            query.extend(cursor.take().map(|cursor| ("page[cursor]".to_owned(), cursor)));

            let response = self
                .api()
                .get("/orgs/{organization}/servers/{server}/sites")
                .url_parameters(self.parameters(&[]))
                .query(query)
                .await?;
            let page = checked("Forge", response)?.json::<Page<SiteAttributes>>()?;

            users.extend(page.data.into_iter().filter_map(|site| site.attributes.user));
            cursor = page.meta.and_then(|meta| meta.next_cursor);

            if cursor.is_none() {
                break;
            }
        }

        Ok(users)
    }

    async fn integration_enabled(&self, site_id: &str, integration: &str) -> laravel::Result<bool> {
        let Some(response) = self
            .get_optional(
                "/orgs/{organization}/servers/{server}/sites/{site}/integrations/{integration}",
                &[("site", site_id), ("integration", integration)],
            )
            .await?
        else {
            return Ok(false);
        };

        Ok(response.json::<IntegrationDocument>()?.data.attributes.enabled)
    }

    async fn switch_integration(&self, site_id: &str, integration: &str, enabled: bool) -> laravel::Result<()> {
        if self.integration_enabled(site_id, integration).await? == enabled {
            return Ok(());
        }

        let path = "/orgs/{organization}/servers/{server}/sites/{site}/integrations/{integration}";
        let request = if enabled {
            self.api().post(path)
        } else {
            self.api().delete(path)
        };
        let response = request
            .url_parameters(self.parameters(&[("site", site_id), ("integration", integration)]))
            .await?;

        if !enabled && response.status() == 404 {
            return Ok(());
        }

        checked("Forge", response)?;

        Ok(())
    }

    async fn delete_recipe(&self, recipe_id: &str) -> laravel::Result<()> {
        let response = self
            .api()
            .delete("/orgs/{organization}/recipes/{recipe}")
            .url_parameters([("organization", self.organization.as_str()), ("recipe", recipe_id)])
            .await?;

        if response.status() != 404 {
            checked("Forge", response)?;
        }

        Ok(())
    }

    async fn find_by_name(&self, path: &str, name: &str) -> laravel::Result<Option<Resource<Named>>> {
        let response = self
            .api()
            .get(path)
            .url_parameters(self.parameters(&[]))
            .query([("filter[name]", name)])
            .await?;
        let found = checked("Forge", response)?.json::<Collection<Named>>()?;

        Ok(found.data.into_iter().find(|resource| resource.attributes.name == name))
    }
}

#[async_trait]
impl Hosting for Forge {
    async fn check(&self) -> laravel::Result<()> {
        self.get("/orgs/{organization}/servers/{server}", &[]).await?;

        Ok(())
    }

    async fn template(&self, site_id: &str) -> laravel::Result<Template> {
        let Some(site) = self.site_attributes(site_id).await? else {
            return Err(laravel::Error::msg(format!(
                "the template site {site_id} doesn't exist on Forge"
            )));
        };
        let env = self
            .content(
                "/orgs/{organization}/servers/{server}/sites/{site}/environment",
                site_id,
            )
            .await?;
        let deploy_script = self
            .content(
                "/orgs/{organization}/servers/{server}/sites/{site}/deployments/script",
                site_id,
            )
            .await?;
        let attributes = site.attributes;
        let user = attributes.user.unwrap_or_else(|| "forge".into());
        let release_folder = match attributes.zero_downtime_deployments {
            Some(true) => format!("/home/{user}/{}/current", attributes.name),
            _ => format!("/home/{user}/{}", attributes.name),
        };
        let root_directory = attributes
            .root_directory
            .as_deref()
            .map(|root| within(root, &release_folder));
        let web_directory = attributes
            .web_directory
            .as_deref()
            .map(|web| within(web, attributes.root_directory.as_deref().unwrap_or(&release_folder)));

        Ok(Template {
            id: site.id,
            domain: attributes.name,
            user,
            env,
            deploy_script,
            settings: json!({
                "type": attributes.app_type.as_deref().map(site_type),
                "php_version": attributes.php_version.as_deref().and_then(php_version),
                "web_directory": web_directory,
                "root_directory": root_directory,
                "zero_downtime_deployments": attributes.zero_downtime_deployments,
            }),
        })
    }

    async fn find_site(&self, domain: &str) -> laravel::Result<Option<Site>> {
        let response = self
            .api()
            .get("/orgs/{organization}/servers/{server}/sites")
            .url_parameters(self.parameters(&[]))
            .query([("filter[name]", domain)])
            .await?;
        let sites = checked("Forge", response)?.json::<Collection<SiteAttributes>>()?;

        Ok(sites
            .data
            .into_iter()
            .find(|site| site.attributes.name == domain)
            .map(site))
    }

    async fn site(&self, site_id: &str) -> laravel::Result<Option<Site>> {
        Ok(self.site_attributes(site_id).await?.map(site))
    }

    async fn create_site(&self, new_site: &NewSite) -> laravel::Result<Site> {
        let settings = &new_site.template.settings;
        let mut body = json!({
            "type": settings["type"].as_str().unwrap_or("other"),
            "name": new_site.domain,
            "domain_mode": self.domain_mode,
            "www_redirect_type": "none",
            "allow_wildcard_subdomains": false,
            "source_control_provider": new_site.source_control,
            "repository": new_site.repository,
            "branch": new_site.branch,
            "install_composer_dependencies": false,
            "push_to_deploy": false,
            "is_isolated": new_site.isolated_user.is_some(),
            "tags": new_site.tags,
        });

        for field in [
            "php_version",
            "web_directory",
            "root_directory",
            "zero_downtime_deployments",
        ] {
            if !settings[field].is_null() {
                body[field] = settings[field].clone();
            }
        }

        if let Some(user) = &new_site.isolated_user {
            body["isolated_user"] = Value::String(user.clone());
        }

        let response = self
            .api()
            .post("/orgs/{organization}/servers/{server}/sites")
            .url_parameters(self.parameters(&[]))
            .json(body)
            .await?;
        let created = checked("Forge", response)?.json::<Document<SiteAttributes>>()?;

        Ok(site(created.data))
    }

    async fn delete_site(&self, site_id: &str) -> laravel::Result<()> {
        let response = self
            .api()
            .delete("/orgs/{organization}/servers/{server}/sites/{site}")
            .url_parameters(self.parameters(&[("site", site_id)]))
            .await?;

        if response.status() == 404 {
            return Ok(());
        }

        checked("Forge", response)?;

        Ok(())
    }

    async fn env(&self, site_id: &str) -> laravel::Result<String> {
        self.content(
            "/orgs/{organization}/servers/{server}/sites/{site}/environment",
            site_id,
        )
        .await
    }

    async fn write_env(&self, site_id: &str, contents: &str) -> laravel::Result<()> {
        let response = self
            .api()
            .put("/orgs/{organization}/servers/{server}/sites/{site}/environment")
            .url_parameters(self.parameters(&[("site", site_id)]))
            .json(json!({ "environment": contents }))
            .await?;

        checked("Forge", response)?;

        Ok(())
    }

    async fn write_deploy_script(&self, site_id: &str, script: &str) -> laravel::Result<()> {
        let response = self
            .api()
            .put("/orgs/{organization}/servers/{server}/sites/{site}/deployments/script")
            .url_parameters(self.parameters(&[("site", site_id)]))
            .json(json!({ "content": script }))
            .await?;

        checked("Forge", response)?;

        Ok(())
    }

    async fn request_certificate(&self, site_id: &str) -> laravel::Result<()> {
        let response = self
            .api()
            .get("/orgs/{organization}/servers/{server}/sites/{site}/domains")
            .url_parameters(self.parameters(&[("site", site_id)]))
            .query([("filter[type]", "primary")])
            .await?;
        let domains = checked("Forge", response)?.json::<Collection<Named>>()?;

        let Some(domain) = domains.data.first() else {
            return Err(laravel::Error::msg("Forge didn't list a primary domain for the site"));
        };

        let response = self
            .api()
            .post("/orgs/{organization}/servers/{server}/sites/{site}/domains/{domain}/certificates")
            .url_parameters(self.parameters(&[("site", site_id), ("domain", &domain.id)]))
            .json(json!({
                "type": "letsencrypt",
                "letsencrypt": { "verification_method": "http-01", "key_type": "ecdsa" },
            }))
            .await?;

        checked("Forge", response)?;

        Ok(())
    }

    async fn deploy(&self, site_id: &str) -> laravel::Result<Deployment> {
        let response = self
            .api()
            .post("/orgs/{organization}/servers/{server}/sites/{site}/deployments")
            .url_parameters(self.parameters(&[("site", site_id)]))
            .await?;
        let deployment = checked("Forge", response)?.json::<Document<Status>>()?;

        Ok(Deployment {
            id: deployment.data.id,
            status: deployment_status(deployment.data.attributes.status.as_deref()),
        })
    }

    async fn deployment(&self, site_id: &str, deployment_id: &str) -> laravel::Result<Deployment> {
        let response = self
            .get(
                "/orgs/{organization}/servers/{server}/sites/{site}/deployments/{deployment}",
                &[("site", site_id), ("deployment", deployment_id)],
            )
            .await?;
        let deployment = response.json::<Document<Status>>()?;

        Ok(Deployment {
            id: deployment.data.id,
            status: deployment_status(deployment.data.attributes.status.as_deref()),
        })
    }

    async fn create_database(&self, database: &NewDatabase) -> laravel::Result<DatabaseStatus> {
        if let Some(existing) = self
            .find_by_name("/orgs/{organization}/servers/{server}/database/schemas", &database.name)
            .await?
        {
            return Ok(database_status(existing.attributes.status.as_deref()));
        }

        let response = self
            .api()
            .post("/orgs/{organization}/servers/{server}/database/schemas")
            .url_parameters(self.parameters(&[]))
            .json(json!({
                "name": database.name,
                "user": database.user,
                "password": database.password,
            }))
            .await?;
        let created = checked("Forge", response)?.json::<Document<Status>>()?;

        Ok(database_status(created.data.attributes.status.as_deref()))
    }

    async fn database_status(&self, name: &str) -> laravel::Result<DatabaseStatus> {
        let found = self
            .find_by_name("/orgs/{organization}/servers/{server}/database/schemas", name)
            .await?;

        Ok(match found {
            Some(schema) => database_status(schema.attributes.status.as_deref()),
            None => DatabaseStatus::Missing,
        })
    }

    async fn delete_database(&self, name: &str) -> laravel::Result<()> {
        let schemas = "/orgs/{organization}/servers/{server}/database/schemas";
        let users = "/orgs/{organization}/servers/{server}/database/users";

        for (collection, path) in [(schemas, "/{id}"), (users, "/{id}")] {
            let Some(found) = self.find_by_name(collection, name).await? else {
                continue;
            };

            let response = self
                .api()
                .delete(format!("{collection}{path}"))
                .url_parameters(self.parameters(&[("id", &found.id)]))
                .await?;

            if response.status() != 404 {
                checked("Forge", response)?;
            }
        }

        Ok(())
    }

    async fn integrations(&self, site_id: &str) -> laravel::Result<Integrations> {
        Ok(Integrations {
            horizon: self.integration_enabled(site_id, "horizon").await?,
            scheduler: self.integration_enabled(site_id, "laravel-scheduler").await?,
        })
    }

    async fn set_integrations(&self, site_id: &str, wanted: Integrations) -> laravel::Result<()> {
        self.switch_integration(site_id, "horizon", wanted.horizon).await?;
        self.switch_integration(site_id, "laravel-scheduler", wanted.scheduler)
            .await
    }

    async fn remove_user(&self, user: &str) -> laravel::Result<UserRemoval> {
        if !is_removable_user(user) {
            return Ok(UserRemoval::Kept("it isn't a user this app made".into()));
        }

        if self.site_users().await?.iter().any(|site_user| site_user == user) {
            return Ok(UserRemoval::Kept("another site still uses it".into()));
        }

        let response = self
            .api()
            .post("/orgs/{organization}/recipes")
            .url_parameters([("organization", self.organization.as_str())])
            .json(json!({
                "name": format!("Remove preview environment user {user}"),
                "user": "root",
                "script": removal_script(user),
            }))
            .await?;

        if is_refused(&response) {
            return Ok(UserRemoval::Kept(RECIPES_REFUSED.into()));
        }

        let recipe = checked("Forge", response)?.json::<Document<Value>>()?.data.id;

        let response = self
            .api()
            .post("/orgs/{organization}/recipes/{recipe}/runs")
            .url_parameters([
                ("organization", self.organization.as_str()),
                ("recipe", recipe.as_str()),
            ])
            .json(json!({ "servers": [self.server_id], "email": false }))
            .await?;

        if is_refused(&response) {
            self.delete_recipe(&recipe).await?;

            return Ok(UserRemoval::Kept(RECIPES_REFUSED.into()));
        }

        if let Err(error) = checked("Forge", response) {
            self.delete_recipe(&recipe).await?;

            return Err(error);
        }

        Ok(UserRemoval::Started(recipe))
    }

    async fn user_removal(&self, removal_id: &str) -> laravel::Result<UserRemovalProgress> {
        let response = self
            .api()
            .get("/orgs/{organization}/recipes/{recipe}/runs")
            .url_parameters([("organization", self.organization.as_str()), ("recipe", removal_id)])
            .await?;
        let runs = checked("Forge", response)?.json::<Collection<RecipeRun>>()?;

        let Some(run) = runs.data.into_iter().next().map(|run| run.attributes) else {
            return Ok(UserRemovalProgress::Running);
        };

        let output = run.output.unwrap_or_default();

        match run.status.as_deref() {
            Some("finished") => {
                self.delete_recipe(removal_id).await?;

                Ok(removal_outcome(&output))
            }
            Some("failed") => {
                self.delete_recipe(removal_id).await?;

                Err(laravel::Error::msg(format!(
                    "Forge couldn't remove the user: {}",
                    last_lines(&output, 5)
                )))
            }
            _ => Ok(UserRemovalProgress::Running),
        }
    }
}

const RECIPES_REFUSED: &str = "the Forge token isn't allowed to run recipes on the server";

const REMOVAL_MARKER: &str = "preview-environments:";

fn is_refused(response: &Response) -> bool {
    matches!(response.status().as_u16(), 401 | 403)
}

pub fn is_removable_user(user: &str) -> bool {
    let bytes = user.as_bytes();

    (1..=32).contains(&bytes.len())
        && bytes[0].is_ascii_lowercase()
        && bytes
            .iter()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'-' | b'_'))
        && !matches!(user, "root" | "forge" | "mysql" | "www-data" | "ubuntu" | "nobody")
}

fn removal_script(user: &str) -> String {
    format!(
        r#"set -eu
user='{user}'
say() {{ echo "{REMOVAL_MARKER} $*"; }}

if ! id "$user" >/dev/null 2>&1; then say removed; exit 0; fi
if [ "$(id -u "$user")" -lt 1000 ]; then say kept it is a system user; exit 0; fi
if grep -qsE "^[[:space:]]*user[[:space:]]*=[[:space:]]*$user[[:space:]]*$" /etc/php/*/fpm/pool.d/*.conf; then say kept PHP still has a pool for it; exit 0; fi
if pgrep -u "$user" >/dev/null; then say kept something is still running as it; exit 0; fi
if [ -d "/home/$user" ] && [ -n "$(find "/home/$user" -mindepth 1 -maxdepth 1 ! -name '.*' -print -quit)" ]; then say kept its home folder still has files in it; exit 0; fi

crontab -r -u "$user" 2>/dev/null || true
userdel -r "$user" 2>/dev/null || userdel "$user"
say removed
"#
    )
}

fn removal_outcome(output: &str) -> UserRemovalProgress {
    let last = output
        .lines()
        .rev()
        .find_map(|line| line.trim().strip_prefix(REMOVAL_MARKER))
        .map(str::trim);

    match last {
        Some("removed") => UserRemovalProgress::Removed,
        Some(reason) if reason.starts_with("kept") => {
            UserRemovalProgress::Kept(reason.trim_start_matches("kept").trim().to_owned())
        }
        _ => UserRemovalProgress::Kept("Forge didn't report what happened".into()),
    }
}

fn last_lines(output: &str, count: usize) -> String {
    let lines: Vec<&str> = output.trim().lines().collect();

    lines[lines.len().saturating_sub(count)..].join("\n")
}

fn site(resource: Resource<SiteAttributes>) -> Site {
    let status = match resource.attributes.status.as_deref() {
        Some("installing" | "creating") | None => SiteStatus::Installing,
        Some("failed") => SiteStatus::Failed,
        Some("removing" | "uninstalling") => SiteStatus::Removing,
        Some(_) => SiteStatus::Ready,
    };

    Site {
        id: resource.id,
        domain: resource.attributes.name,
        user: resource.attributes.user.unwrap_or_else(|| "forge".into()),
        status,
    }
}

fn deployment_status(status: Option<&str>) -> DeploymentStatus {
    match status {
        Some("finished") => DeploymentStatus::Finished,
        Some("failed" | "failed-build" | "cancelled") => DeploymentStatus::Failed,
        _ => DeploymentStatus::Running,
    }
}

fn database_status(status: Option<&str>) -> DatabaseStatus {
    match status {
        Some("installed") => DatabaseStatus::Ready,
        Some("removing") => DatabaseStatus::Missing,
        _ => DatabaseStatus::Installing,
    }
}

fn flag<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<bool, D::Error> {
    Ok(match Value::deserialize(deserializer)? {
        Value::Bool(flag) => flag,
        Value::Number(number) => number.as_i64().is_some_and(|number| number != 0),
        Value::String(text) => matches!(text.trim(), "true" | "1" | "yes" | "enabled" | "on"),
        _ => false,
    })
}

fn id<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    match Value::deserialize(deserializer)? {
        Value::String(id) => Ok(id),
        Value::Number(id) => Ok(id.to_string()),
        other => Err(serde::de::Error::custom(format!("expected an ID, found {other}"))),
    }
}

fn default_api_url() -> String {
    "https://forge.laravel.com/api".into()
}

fn default_domain_mode() -> String {
    "custom".into()
}

fn site_type(app_type: &str) -> String {
    const SITE_TYPES: [&str; 9] = [
        "laravel",
        "symfony",
        "statamic",
        "wordpress",
        "phpmyadmin",
        "php",
        "nextjs",
        "nuxtjs",
        "static-html",
    ];
    let site_type = app_type.to_ascii_lowercase().replace('.', "").replace(' ', "-");

    match SITE_TYPES.contains(&site_type.as_str()) {
        true => site_type,
        false => "other".into(),
    }
}

fn php_version(shown: &str) -> Option<String> {
    let digits: String = shown.chars().filter(char::is_ascii_digit).collect();

    (!digits.is_empty()).then(|| format!("php{digits}"))
}

fn within(path: &str, folder: &str) -> String {
    match path.strip_prefix(folder) {
        Some("") => "/".into(),
        Some(rest) if rest.starts_with('/') => rest.into(),
        _ => path.into(),
    }
}
