mod support;

use app::models::{Environment, EnvironmentStatus};
use app::workflows::CreateEnvironment;
use laravel::process;
use laravel::testing::prelude::*;
use laravel::workflow;

#[laravel::test]
async fn the_check_command_accepts_good_settings(app: Application) {
    app.command("preview:check --offline")
        .await
        .assert_successful()
        .assert_error_output_contains("The config file is valid.");
}

#[laravel::test]
async fn the_check_command_reaches_every_provider(app: Application) {
    let (_http, _lab) = support::fake_lab();
    let processes = process::fake()
        .with(support::ZFS_HELPER, "")
        .with(support::CLEANING_HELPER, "")
        .prevent_stray_processes();

    app.command("preview:check")
        .await
        .assert_successful()
        .assert_error_output_contains("Reach lab")
        .assert_error_output_contains("Read the api template site on lab")
        .assert_error_output_contains("Reach acme/suite")
        .assert_error_output_contains("Check the cleaning room for lab");

    processes
        .assert_ran("sudo -n /usr/local/sbin/preview-environments-zfs check mariadb")
        .assert_ran("sudo -n /usr/local/sbin/preview-environments-cleaning check mariadb");
}

#[laravel::test]
async fn the_list_command_shows_active_environments(app: Application) {
    support::planned_environment("demo", EnvironmentStatus::Ready).await;

    app.command("preview:list")
        .await
        .assert_successful()
        .assert_output_contains("demo")
        .assert_output_contains("https://api-demo.example.dev");
}

#[laravel::test]
async fn environments_can_be_created_from_the_command_line(app: Application) -> laravel::Result<()> {
    let workflows = workflow::fake();

    app.command("preview:create demo --from api=feature/login")
        .await
        .assert_successful()
        .assert_error_output_contains("Setting up demo.");

    let environment = Environment::first_where(Environment::active_name.eq("demo"))
        .await?
        .expect("the environment was saved");

    assert_eq!(environment.user_id, None);
    assert_eq!(environment.site("api").expect("api is planned").from, "feature/login");
    workflows.assert_started::<CreateEnvironment>();

    Ok(())
}

#[laravel::test]
async fn the_command_line_explains_refusals(app: Application) {
    let workflows = workflow::fake();

    app.command("preview:create Not_Valid")
        .await
        .assert_failed()
        .assert_error_output_contains("Use 2 to 20 lowercase letters");

    app.command("preview:create demo --from api")
        .await
        .assert_failed()
        .assert_error_output_contains("should look like site=branch");

    workflows.assert_nothing_started();
}
