use laravel::crypt::Encrypted;
use laravel::db::Json;
use laravel::model::{BelongsTo, Faker, HasMany, IntoCreate, create, factory, model};
use laravel::prelude::*;
use laravel::time::Timestamp;
use laravel::workflow::RunId;
use serde::{Deserialize, Serialize};

use crate::models::{SavePoint, User};
use crate::support::database::Connection;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum EnvironmentStatus {
    Creating,
    Ready,
    Resetting,
    Redeploying,
    Saving,
    Restoring,
    Deleting,
    Deleted,
    Failed,
}

impl EnvironmentStatus {
    pub fn is_busy(self) -> bool {
        matches!(
            self,
            Self::Creating | Self::Resetting | Self::Redeploying | Self::Saving | Self::Restoring | Self::Deleting
        )
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Creating => "Setting up",
            Self::Ready => "Ready",
            Self::Resetting => "Resetting the database",
            Self::Redeploying => "Redeploying",
            Self::Saving => "Saving the database",
            Self::Restoring => "Restoring the database",
            Self::Deleting => "Deleting",
            Self::Deleted => "Deleted",
            Self::Failed => "Needs attention",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EnvironmentSite {
    pub key: String,
    pub domain: String,
    pub url: String,
    pub repository: String,
    pub source_control: String,
    pub branch: String,
    pub from: String,
    pub template_id: String,
    pub user: String,
    pub isolated: bool,
    #[serde(default)]
    pub owns_user: bool,
    pub database: bool,
    pub redis: bool,
    pub lets_encrypt: bool,
    #[serde(default)]
    pub horizon: Option<bool>,
    #[serde(default)]
    pub scheduler: Option<bool>,
    pub env: Vec<(String, String)>,
    #[serde(default)]
    pub site_id: Option<String>,
}

#[model]
pub struct Environment {
    pub id: u64,
    pub name: String,
    pub active_name: Option<String>,
    pub server: String,
    pub status: EnvironmentStatus,
    pub sites: Json<Vec<EnvironmentSite>>,
    #[serde(skip)]
    pub connection: Option<Encrypted<Connection>>,
    pub redis_first: Option<u32>,
    pub user_id: Option<u64>,
    pub run_id: Option<RunId>,
    pub failure: Option<String>,
    pub notice: Option<String>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    pub deleted_at: Option<Timestamp>,

    #[belongs_to]
    pub user: BelongsTo<Option<User>>,
    #[has_many]
    pub save_points: HasMany<SavePoint>,
}

impl Environment {
    pub fn is_valid_name(name: &str) -> bool {
        let bytes = name.as_bytes();

        (2..=20).contains(&bytes.len())
            && bytes[0].is_ascii_lowercase()
            && bytes[bytes.len() - 1] != b'-'
            && !name.contains("--")
            && bytes
                .iter()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || *byte == b'-')
    }

    pub fn is_active(&self) -> bool {
        self.active_name.is_some()
    }

    pub fn site(&self, key: &str) -> Option<&EnvironmentSite> {
        self.sites.iter().find(|site| site.key == key)
    }

    pub fn own_users(&self) -> Vec<String> {
        own_users(&self.sites)
    }

    pub fn database_users(&self) -> Vec<String> {
        let mut users: Vec<String> = self
            .sites
            .iter()
            .filter(|site| site.database)
            .map(|site| site.user.clone())
            .collect();

        users.sort();
        users.dedup();
        users
    }
}

pub fn own_users(sites: &[EnvironmentSite]) -> Vec<String> {
    let mut users: Vec<String> = sites
        .iter()
        .filter(|site| site.isolated && site.owns_user)
        .map(|site| site.user.clone())
        .collect();

    users.sort();
    users.dedup();
    users
}

#[factory(Environment)]
pub struct EnvironmentFactory;

impl EnvironmentFactory {
    fn definition(fake: &mut Faker) -> impl IntoCreate<Environment> {
        let name = format!("env-{}", fake.unique().number(1000..999_999u32));

        create!(Environment {
            name: &name,
            active_name: &name,
            server: "lab",
            status: EnvironmentStatus::Ready,
            sites: Vec::<EnvironmentSite>::new(),
            user: User::factory(),
        })
    }

    pub fn status(self, status: EnvironmentStatus) -> Self {
        self.state(move |environment, _| environment.status(status))
    }
}
