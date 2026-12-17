use laravel::prelude::*;

use crate::actions::environments;
use crate::http::handlers::environments::show;
use crate::models::{Environment, User};

pub async fn store(Authenticated(user): Authenticated<User>, environment: Environment) -> laravel::Result<Redirect> {
    environments::redeploy(environment.clone(), Some(&user)).await?;

    Ok(redirect!(show, &environment).with("status", "Redeploying the sites."))
}
