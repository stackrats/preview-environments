mod support;

use app::models::User;
use laravel::auth::social::{self, Provider};
use laravel::model::create;
use laravel::testing::prelude::*;

fn github_profile(id: &str, login: &str) -> social::User {
    let mut profile: social::User = social::User::fake(id)
        .name("The Octocat")
        .verified_email("octocat@example.com")
        .into();
    profile.provider = Provider::GITHUB;
    profile.nickname = Some(login.to_owned());
    profile
}

#[laravel::test]
async fn guests_are_sent_to_sign_in(app: Application) {
    app.get("/").await.assert_redirect_to("/login");
    app.get("/login").await.assert_ok().assert_inertia().component("Login");
}

#[laravel::test]
async fn sign_in_starts_at_github(app: Application) {
    let social = social::fake();

    app.get("/auth/github/redirect").await.assert_redirect();

    social.assert_redirected(Provider::GITHUB);
}

#[laravel::test]
async fn allowed_people_sign_in_with_github(app: Application) -> laravel::Result<()> {
    let _social = social::fake().with(Provider::GITHUB, github_profile("583231", "Octocat"));

    app.get("/auth/github/callback")
        .await
        .assert_redirect_to("/")
        .assert_authenticated();

    let user = User::query()
        .filter(User::github_id.eq("583231"))
        .first()
        .await?
        .expect("the person was added");

    assert_eq!(user.login, "Octocat");
    assert_eq!(user.name, "The Octocat");
    assert_eq!(user.email.as_deref(), Some("octocat@example.com"));

    Ok(())
}

#[laravel::test]
async fn signing_in_again_updates_the_same_person(app: Application) -> laravel::Result<()> {
    create!(User::factory() { github_id: "583231", login: "octocat", name: "Old name" }).await?;
    let _social = social::fake().with(Provider::GITHUB, github_profile("583231", "octocat"));

    app.get("/auth/github/callback").await.assert_authenticated();

    assert_eq!(User::query().count().await?, 1);
    assert_eq!(
        User::query().first().await?.expect("the person exists").name,
        "The Octocat"
    );

    Ok(())
}

#[laravel::test]
async fn people_who_are_not_on_the_list_are_turned_away(app: Application) -> laravel::Result<()> {
    let _social = social::fake().with(Provider::GITHUB, github_profile("1", "stranger"));

    app.get("/auth/github/callback")
        .await
        .assert_redirect_to("/login")
        .assert_session_has(
            "status",
            "You don't have access yet. Ask whoever looks after preview environments to add your GitHub username.",
        )
        .assert_guest();

    assert_eq!(User::query().count().await?, 0);

    Ok(())
}

#[laravel::test]
async fn cancelling_at_github_goes_back_to_sign_in(app: Application) {
    let _social = social::fake().denied(Provider::GITHUB);

    app.get("/auth/github/callback")
        .await
        .assert_redirect_to("/login")
        .assert_guest();
}

#[laravel::test]
async fn people_removed_from_the_list_lose_access(app: Application) -> laravel::Result<()> {
    let removed = create!(User::factory() { login: "someone-else" }).await?;

    app.get("/")
        .acting_as(&removed)
        .await
        .assert_redirect_to("/login")
        .assert_session_has("status", "You no longer have access.");

    Ok(())
}

#[laravel::test]
async fn signing_out_ends_the_session(app: Application) {
    let user = support::person().await;

    app.post("/logout")
        .acting_as(&user)
        .await
        .assert_redirect_to("/login")
        .assert_guest();
}
