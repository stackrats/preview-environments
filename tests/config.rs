use app::config::preview;
use laravel::testing::prelude::*;

fn with_broken_settings() -> Application {
    app::testing::configure()
        .with_env("PREVIEW_CONFIG", "tests/fixtures/broken.toml")
        .create()
}

fn with_example_settings() -> Application {
    app::testing::configure()
        .with_env("PREVIEW_CONFIG", "preview-environments.example.toml")
        .create()
}

fn with_missing_settings() -> Application {
    app::testing::configure()
        .with_env("PREVIEW_CONFIG", "tests/fixtures/nothing-here.toml")
        .create()
}

#[laravel::test]
async fn the_lab_settings_load_with_their_defaults(_app: Application) {
    let preview = preview::preview().expect("the settings load");
    let server = preview.server("lab").expect("the lab server exists");
    let api = preview.site("api").expect("the api site exists");
    let suite = preview.site("suite").expect("the suite site exists");

    assert_eq!(preview.branch, "lab/{name}");
    assert_eq!(server.user, "forge");
    assert_eq!(server.max_environments, 2);
    assert!(server.lets_encrypt);
    assert_eq!(api.from, "main");
    assert_eq!(api.source_control, "github");
    assert!(api.database);
    assert_eq!(suite.lets_encrypt, Some(false));
}

#[laravel::test(app = with_example_settings)]
async fn the_example_settings_are_valid(_app: Application) {
    let preview = preview::preview().unwrap_or_else(|problems| panic!("{problems}"));

    assert_eq!(preview.sites.len(), 2);
}

#[laravel::test(app = with_broken_settings)]
async fn broken_settings_list_every_problem(_app: Application) {
    let problems = preview::preview().expect_err("the settings are broken").0;
    let listed = problems.join("\n");

    for expected in [
        "${NOT_SET_ANYWHERE}",
        "`branch` is `lab`",
        "`default_server` is `missing`",
        "cloudy",
        "oracle",
        "SQLite has none; use the `zfs` driver",
        "`sites.api.subdomain` needs {name} in it",
        "{sites.web.url}",
        "needs a `redis` setting",
        "`cleaning.tables.users.email` is \"scramble\"",
        "`cleaning.tables.orders` is 12",
    ] {
        assert!(
            listed.contains(expected),
            "expected a problem mentioning {expected}, got:\n{listed}"
        );
    }
}

#[laravel::test(app = with_missing_settings)]
async fn missing_settings_say_where_they_were_expected(_app: Application) {
    let problems = preview::preview().expect_err("there are no settings").0;

    assert!(problems.iter().any(|problem| problem.contains("nothing-here.toml")));
}

#[laravel::test(app = with_broken_settings)]
async fn people_can_still_sign_in_and_see_what_is_wrong(app: Application) -> laravel::Result<()> {
    let user = app::models::User::factory().create().login("octocat").await?;

    app.get("/")
        .acting_as(&user)
        .await
        .assert_ok()
        .assert_inertia()
        .component("Environments/Index")
        .has("problems.0");

    Ok(())
}

#[laravel::test(app = with_broken_settings)]
async fn the_check_command_fails_on_broken_settings(app: Application) {
    app.command("preview:check --offline")
        .await
        .assert_failed()
        .assert_error_output_contains("The config file has problems")
        .assert_output_contains("`default_server` is `missing`");
}

#[laravel::test(app = with_broken_settings)]
async fn new_environments_wait_until_the_settings_are_fixed(app: Application) -> laravel::Result<()> {
    let user = app::models::User::factory().create().login("octocat").await?;

    app.get("/environments/create")
        .acting_as(&user)
        .await
        .assert_redirect_to("/")
        .assert_session_has("status", "The settings need fixing before environments can be created.");

    app.post("/environments")
        .acting_as(&user)
        .json(json!({ "name": "demo" }))
        .await
        .assert_redirect_to("/");

    assert!(app::models::Environment::query().first().await?.is_none());

    Ok(())
}
