use laravel::model::{BelongsTo, Faker, IntoCreate, create, factory, model};
use laravel::prelude::*;
use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};

use crate::models::User;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum RefreshStatus {
    Running,
    Finished,
    Failed,
}

#[model]
pub struct Refresh {
    pub id: u64,
    pub server: String,
    pub status: RefreshStatus,
    pub snapshot: Option<String>,
    pub failure: Option<String>,
    pub step: Option<String>,
    pub user_id: Option<u64>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    pub finished_at: Option<Timestamp>,

    #[belongs_to]
    pub user: BelongsTo<Option<User>>,
}

#[factory(Refresh)]
pub struct RefreshFactory;

impl RefreshFactory {
    fn definition(_fake: &mut Faker) -> impl IntoCreate<Refresh> {
        create!(Refresh {
            server: "lab",
            status: RefreshStatus::Running,
        })
    }
}
