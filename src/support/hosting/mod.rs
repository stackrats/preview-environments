use async_trait::async_trait;
use serde::{Deserialize, Serialize};

use crate::config::preview::Server;

mod forge;

pub use forge::Forge;

#[async_trait]
pub trait Hosting: Send + Sync {
    async fn check(&self) -> laravel::Result<()>;

    async fn template(&self, site_id: &str) -> laravel::Result<Template>;

    async fn find_site(&self, domain: &str) -> laravel::Result<Option<Site>>;

    async fn site(&self, site_id: &str) -> laravel::Result<Option<Site>>;

    async fn create_site(&self, site: &NewSite) -> laravel::Result<Site>;

    async fn delete_site(&self, site_id: &str) -> laravel::Result<()>;

    async fn env(&self, site_id: &str) -> laravel::Result<String>;

    async fn write_env(&self, site_id: &str, contents: &str) -> laravel::Result<()>;

    async fn write_deploy_script(&self, site_id: &str, script: &str) -> laravel::Result<()>;

    async fn request_certificate(&self, site_id: &str) -> laravel::Result<()>;

    async fn deploy(&self, site_id: &str) -> laravel::Result<Deployment>;

    async fn deployment(&self, site_id: &str, deployment_id: &str) -> laravel::Result<Deployment>;

    async fn create_database(&self, database: &NewDatabase) -> laravel::Result<DatabaseStatus>;

    async fn database_status(&self, name: &str) -> laravel::Result<DatabaseStatus>;

    async fn delete_database(&self, name: &str) -> laravel::Result<()>;

    async fn integrations(&self, site_id: &str) -> laravel::Result<Integrations>;

    async fn set_integrations(&self, site_id: &str, wanted: Integrations) -> laravel::Result<()>;

    async fn remove_user(&self, user: &str) -> laravel::Result<UserRemoval>;

    async fn user_removal(&self, removal_id: &str) -> laravel::Result<UserRemovalProgress>;
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Template {
    pub id: String,
    pub domain: String,
    pub user: String,
    pub env: String,
    pub deploy_script: String,
    pub settings: serde_json::Value,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Site {
    pub id: String,
    pub domain: String,
    pub user: String,
    pub status: SiteStatus,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SiteStatus {
    Installing,
    Ready,
    Failed,
    Removing,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct NewSite {
    pub domain: String,
    pub template: Template,
    pub source_control: String,
    pub repository: String,
    pub branch: String,
    pub isolated_user: Option<String>,
    pub tags: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Deployment {
    pub id: String,
    pub status: DeploymentStatus,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeploymentStatus {
    Running,
    Finished,
    Failed,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct NewDatabase {
    pub name: String,
    pub user: String,
    pub password: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DatabaseStatus {
    Installing,
    Ready,
    Missing,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Integrations {
    pub horizon: bool,
    pub scheduler: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum UserRemoval {
    Started(String),
    Kept(String),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum UserRemovalProgress {
    Running,
    Removed,
    Kept(String),
}

pub fn validate(server: &Server) -> Result<(), String> {
    match server.provider.as_str() {
        "forge" => Forge::from_server(server).map(drop),
        other => Err(format!(
            "`{other}` isn't a hosting provider this app supports yet; use `forge`"
        )),
    }
}

pub fn for_server(server: &Server) -> laravel::Result<Box<dyn Hosting>> {
    match server.provider.as_str() {
        "forge" => Ok(Box::new(Forge::from_server(server).map_err(laravel::Error::msg)?)),
        other => Err(laravel::Error::msg(format!("unknown hosting provider `{other}`"))),
    }
}
