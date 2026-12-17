use laravel::auth::Auth;
use laravel::inertia::{self, Inertia, Page, props};
use laravel::prelude::*;

use crate::models::User;

#[laravel::auth::page(login)]
pub async fn create() -> Page {
    inertia::render("Login", props! {})
}

pub async fn destroy(auth: Auth<User>, inertia: Inertia) -> laravel::Result<Redirect> {
    auth.logout().await?;

    inertia.clear_history();

    Ok(redirect!(create))
}
