mod support;

use app::models::{Environment, EnvironmentStatus};
use app::workflows::{CreateEnvironment, DeleteEnvironment, ResetEnvironment, SaveEnvironment};
use laravel::testing::prelude::*;
use laravel::workflow;

#[laravel::test]
async fn the_list_shows_active_environments(app: Application) -> laravel::Result<()> {
    let user = support::person().await;
    support::planned_environment("demo", EnvironmentStatus::Ready).await;

    app.get("/")
        .acting_as(&user)
        .await
        .assert_ok()
        .assert_inertia()
        .component("Environments/Index")
        .equals("environments.0.name", "demo")
        .equals("environments.0.sites.0.url", "https://api-demo.example.dev")
        .equals("environments.0.sites.1.url", "http://suite-demo.example.dev")
        .equals("problems", json!([]));

    Ok(())
}

#[laravel::test]
async fn the_create_screen_shows_room_on_each_server(app: Application) {
    let user = support::person().await;
    support::planned_environment("demo", EnvironmentStatus::Ready).await;

    app.get("/environments/create")
        .acting_as(&user)
        .await
        .assert_ok()
        .assert_inertia()
        .component("Environments/Create")
        .equals("servers.0.name", "lab")
        .equals("servers.0.used", 1)
        .equals("servers.0.capacity", 2)
        .equals("sites.0.key", "api")
        .equals("branch", "lab/{name}");
}

#[laravel::test]
async fn creating_an_environment_starts_setting_it_up(app: Application) -> laravel::Result<()> {
    let workflows = workflow::fake();
    let user = support::person().await;

    app.post("/environments")
        .acting_as(&user)
        .json(json!({ "name": " Demo ", "from": { "api": "feature/login", "suite": "" } }))
        .await
        .assert_redirect();

    let environment = Environment::query().first().await?.expect("the environment was saved");

    assert_eq!(environment.name, "demo");
    assert_eq!(environment.status, EnvironmentStatus::Creating);
    assert_eq!(environment.redis_first, Some(2));
    assert_eq!(environment.user_id, Some(user.id));
    assert_eq!(environment.site("api").expect("api is planned").from, "feature/login");
    assert_eq!(environment.site("suite").expect("suite is planned").from, "main");
    assert_eq!(environment.site("api").expect("api is planned").branch, "lab/demo");

    workflows.assert_started_where::<CreateEnvironment>(|run| run.environment_id == environment.id);

    Ok(())
}

#[laravel::test]
async fn each_environment_gets_its_own_redis_databases(app: Application) -> laravel::Result<()> {
    let _workflows = workflow::fake();
    let user = support::person().await;

    for name in ["first", "second"] {
        app.post("/environments")
            .acting_as(&user)
            .json(json!({ "name": name }))
            .await
            .assert_redirect();
    }

    let blocks: Vec<Option<u32>> = Environment::query()
        .order_by(Environment::id.asc())
        .get()
        .await?
        .iter()
        .map(|environment| environment.redis_first)
        .collect();

    assert_eq!(blocks, [Some(2), Some(4)]);

    Ok(())
}

#[laravel::test]
async fn names_must_be_short_lowercase_and_unused(app: Application) {
    let _workflows = workflow::fake();
    let user = support::person().await;
    support::planned_environment("demo", EnvironmentStatus::Ready).await;

    for name in ["9lives", "a", "has--dashes", "ends-", "way-too-long-for-a-name", "demo"] {
        app.post("/environments")
            .acting_as(&user)
            .json(json!({ "name": name }))
            .await
            .assert_invalid(&["name"]);
    }
}

#[laravel::test]
async fn branches_and_sites_to_start_from_are_checked(app: Application) {
    let workflows = workflow::fake();
    let user = support::person().await;

    app.post("/environments")
        .acting_as(&user)
        .json(json!({ "name": "demo", "from": { "api": "../etc" } }))
        .await
        .assert_invalid(&["from.api"]);

    app.post("/environments")
        .acting_as(&user)
        .json(json!({ "name": "demo", "from": { "web": "main" } }))
        .await
        .assert_invalid(&["from"]);

    workflows.assert_nothing_started();
}

#[laravel::test]
async fn a_full_server_takes_no_more_environments(app: Application) {
    let workflows = workflow::fake();
    let user = support::person().await;
    support::planned_environment("first", EnvironmentStatus::Ready).await;
    support::planned_environment("second", EnvironmentStatus::Ready).await;

    app.post("/environments")
        .acting_as(&user)
        .json(json!({ "name": "third" }))
        .await
        .assert_invalid_messages(&[("name", "as many as it can hold")]);

    workflows.assert_nothing_started();
}

#[laravel::test]
async fn the_environment_screen_shows_its_sites(app: Application) {
    let user = support::person().await;
    let environment = support::planned_environment("demo", EnvironmentStatus::Ready).await;

    app.get(format!("/environments/{}", environment.id))
        .acting_as(&user)
        .await
        .assert_ok()
        .assert_inertia()
        .component("Environments/Show")
        .equals("environment.status_label", "Ready")
        .equals(
            "environment.sites.0.branch_url",
            "https://github.com/acme/api/tree/lab/demo",
        )
        .equals("supports_save_points", true);
}

#[laravel::test]
async fn resetting_starts_a_reset(app: Application) -> laravel::Result<()> {
    let workflows = workflow::fake();
    let user = support::person().await;
    let environment = support::planned_environment("demo", EnvironmentStatus::Ready).await;

    app.post(format!("/environments/{}/reset", environment.id))
        .acting_as(&user)
        .await
        .assert_redirect()
        .assert_session_has("status", "Resetting the database.");

    workflows.assert_started_where::<ResetEnvironment>(|run| run.environment_id == environment.id);
    assert_eq!(
        Environment::find_or_fail(environment.id).await?.status,
        EnvironmentStatus::Resetting
    );

    Ok(())
}

#[laravel::test]
async fn busy_environments_refuse_other_work(app: Application) {
    let workflows = workflow::fake();
    let user = support::person().await;
    let environment = support::planned_environment("demo", EnvironmentStatus::Creating).await;

    app.post(format!("/environments/{}/reset", environment.id))
        .acting_as(&user)
        .await
        .assert_invalid(&["environment"]);

    app.post(format!("/environments/{}/save-points", environment.id))
        .acting_as(&user)
        .json(json!({ "label": "Before the import" }))
        .await
        .assert_invalid(&["environment"]);

    workflows.assert_nothing_started();
}

#[laravel::test]
async fn saving_starts_a_save_with_the_label(app: Application) {
    let workflows = workflow::fake();
    let user = support::person().await;
    let environment = support::planned_environment("demo", EnvironmentStatus::Ready).await;

    app.post(format!("/environments/{}/save-points", environment.id))
        .acting_as(&user)
        .json(json!({ "label": "Before the import" }))
        .await
        .assert_redirect();

    workflows.assert_started_where::<SaveEnvironment>(|run| {
        run.environment_id == environment.id && run.label == "Before the import" && run.user_id == Some(user.id)
    });
}

#[laravel::test]
async fn deleting_starts_the_clean_up(app: Application) -> laravel::Result<()> {
    let workflows = workflow::fake();
    let user = support::person().await;
    let environment = support::planned_environment("demo", EnvironmentStatus::Ready).await;

    app.delete(format!("/environments/{}", environment.id))
        .acting_as(&user)
        .json(json!({ "with_branches": true }))
        .await
        .assert_redirect()
        .assert_session_has("status", "Deleting the environment.");

    workflows.assert_started_where::<DeleteEnvironment>(|run| {
        run.environment_id == environment.id && run.with_branches && run.remove_users
    });
    assert_eq!(
        Environment::find_or_fail(environment.id).await?.status,
        EnvironmentStatus::Deleting
    );

    Ok(())
}

#[laravel::test]
async fn people_can_keep_the_linux_users_when_deleting(app: Application) {
    let workflows = workflow::fake();
    let user = support::person().await;
    let environment = support::planned_environment("demo", EnvironmentStatus::Ready).await;

    app.delete(format!("/environments/{}", environment.id))
        .acting_as(&user)
        .json(json!({ "remove_users": false }))
        .await
        .assert_redirect();

    workflows.assert_started_where::<DeleteEnvironment>(|run| !run.with_branches && !run.remove_users);
}
