use laravel::prelude::*;

use crate::actions::refreshes;
use crate::http::handlers::servers::index;
use crate::models::User;

pub async fn store(
    Authenticated(user): Authenticated<User>,
    Params(server): Params<String>,
) -> laravel::Result<Redirect> {
    refreshes::start(&server, Some(&user)).await?;

    Ok(redirect!(index).with("status", "Refreshing the golden copy. This can take a while."))
}
