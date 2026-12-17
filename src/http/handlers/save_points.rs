use laravel::prelude::*;

use crate::actions::environments;
use crate::http::handlers::environments::show;
use crate::models::{Environment, SavePoint, User};

#[laravel::input]
#[validate(authenticated)]
pub struct StoreSavePoint {
    #[validate(max_length(100))]
    pub label: Option<String>,
}

pub async fn store(
    Authenticated(user): Authenticated<User>,
    environment: Environment,
    Valid(form): Valid<StoreSavePoint>,
) -> laravel::Result<Redirect> {
    environments::save(environment.clone(), form.label, Some(&user)).await?;

    Ok(redirect!(show, &environment).with("status", "Saving the database."))
}

pub async fn destroy(save_point: SavePoint) -> laravel::Result<Redirect> {
    let environment = Environment::find_or_fail(save_point.environment_id).await?;

    environments::forget(save_point).await?;

    Ok(redirect!(show, &environment).with("status", "Save point removed."))
}
