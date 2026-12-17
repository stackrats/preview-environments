use laravel::model::{BelongsTo, Faker, IntoCreate, create, factory, model};
use laravel::time::Timestamp;

use crate::models::{Environment, User};

#[model]
pub struct SavePoint {
    pub id: u64,
    pub environment_id: u64,
    pub name: String,
    pub label: String,
    pub user_id: Option<u64>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,

    #[belongs_to]
    pub environment: BelongsTo<Environment>,
    #[belongs_to]
    pub user: BelongsTo<Option<User>>,
}

#[factory(SavePoint)]
pub struct SavePointFactory;

impl SavePointFactory {
    fn definition(fake: &mut Faker) -> impl IntoCreate<SavePoint> {
        create!(SavePoint {
            environment: Environment::factory(),
            user: User::factory(),
            name: format!("save-{}", fake.unique().number(1000..999_999u32)),
            label: fake.words(3),
        })
    }
}
