use laravel::prelude::*;

use crate::actions::environments;
use crate::http::handlers::environments::show;
use crate::models::{Environment, SavePoint, User};

pub async fn store(Authenticated(user): Authenticated<User>, save_point: SavePoint) -> laravel::Result<Redirect> {
    let environment = Environment::find_or_fail(save_point.environment_id).await?;

    environments::restore(save_point, Some(&user)).await?;

    Ok(redirect!(show, &environment).with("status", "Restoring the save point."))
}
