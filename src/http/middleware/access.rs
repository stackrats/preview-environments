use laravel::auth::Auth;
use laravel::config::Section;
use laravel::http::{Next, Request, Response, middleware};
use laravel::prelude::*;

use crate::config::preview::Access;
use crate::http::handlers::sessions;
use crate::models::User;

#[middleware]
pub async fn ensure_allowed(
    auth: Auth<User>,
    access: Section<Access>,
    request: Request,
    next: Next,
) -> laravel::Result<Response> {
    if let Some(user) = auth.user().await?
        && !access.allows(&user.login)
    {
        auth.logout().await?;

        return Ok(redirect!(sessions::create)
            .with("status", "You no longer have access.")
            .into_response());
    }

    Ok(next.run(request).await)
}
