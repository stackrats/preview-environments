use laravel::auth::{Authenticatable, RememberToken};
use laravel::hash::PasswordHash;
use laravel::model::{Faker, IntoCreate, create, factory, model};
use laravel::time::Timestamp;

#[model]
#[derive(Authenticatable)]
pub struct User {
    pub id: u64,
    pub github_id: String,
    pub login: String,
    pub name: String,
    pub email: Option<String>,
    pub avatar: Option<String>,
    #[serde(skip)]
    pub password: Option<PasswordHash>,
    #[serde(skip)]
    pub remember_token: Option<RememberToken>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

#[factory(User)]
pub struct UserFactory;

impl UserFactory {
    fn definition(fake: &mut Faker) -> impl IntoCreate<User> {
        create!(User {
            github_id: fake.unique().number(1..100_000_000u64).to_string(),
            login: fake.unique().user_name(),
            name: fake.name(),
            email: fake.unique().email(),
        })
    }
}
