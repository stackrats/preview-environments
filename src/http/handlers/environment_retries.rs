use laravel::prelude::*;

use crate::actions::environments;
use crate::http::handlers::environments::show;
use crate::models::Environment;

pub async fn store(environment: Environment) -> laravel::Result<Redirect> {
    environments::retry(environment.clone()).await?;

    Ok(redirect!(show, &environment).with("status", "Trying again."))
}
