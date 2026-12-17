use laravel::auth::Auth;
use laravel::auth::social::{self, Provider};
use laravel::config::Section;
use laravel::model::create;
use laravel::prelude::*;

use crate::config::preview::Access;
use crate::http::handlers::{environments, sessions};
use crate::models::User;

pub async fn redirect() -> laravel::Result<Redirect> {
    social::redirect(Provider::GITHUB)
}

pub async fn callback(auth: Auth<User>, access: Section<Access>) -> laravel::Result<Redirect> {
    let profile = match social::user(Provider::GITHUB).await {
        Ok(profile) => profile,
        Err(social::Error::Denied) => return Ok(redirect!(sessions::create)),
        Err(error) => return Err(error.into()),
    };

    let login = profile.nickname.clone().unwrap_or_default();

    if login.is_empty() || !access.allows(&login) {
        return Ok(redirect!(sessions::create).with(
            "status",
            "You don't have access yet. Ask whoever looks after preview environments to add your GitHub username.",
        ));
    }

    let user = User::update_or_create(
        User::github_id.eq(&profile.id),
        create!(User {
            login: &login,
            name: profile.name.as_deref().unwrap_or(&login),
            email: profile.email.as_ref().map(|email| email.address.clone()),
            avatar: profile.avatar.clone(),
            ..
        }),
    )
    .await?;

    auth.login(&user).remember(true).await?;

    Ok(Redirect::intended(environments::index, ()))
}
