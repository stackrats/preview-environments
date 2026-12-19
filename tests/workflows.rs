mod support;

use app::models::{Environment, EnvironmentSite, EnvironmentStatus, SavePoint};
use app::support::env_file;
use app::workflows::{
    CreateEnvironment, DeleteEnvironment, RedeployEnvironment, ResetEnvironment, RestoreEnvironment, SaveEnvironment,
};
use laravel::model::{create, update};
use laravel::process;
use laravel::testing::prelude::*;
use laravel::time::ToSpan;

async fn set_up(app: &Application, lab: &support::FakeLab) -> Environment {
    let environment = support::planned_environment("demo", EnvironmentStatus::Creating).await;

    app.workflow(CreateEnvironment {
        environment_id: environment.id,
    })
    .await
    .assert_completed();

    assert!(lab.site_named("api-demo.example.dev").is_some());

    Environment::find_or_fail(environment.id)
        .await
        .expect("the environment exists")
}

#[laravel::test]
async fn setting_up_builds_every_site_from_its_template(app: Application) -> laravel::Result<()> {
    let (_http, lab) = support::fake_lab();
    let processes = process::fake().with(support::ZFS_HELPER, "").prevent_stray_processes();

    let environment = set_up(&app, &lab).await;

    assert_eq!(environment.status, EnvironmentStatus::Ready);
    assert!(environment.connection.is_some());
    assert!(environment.sites.iter().all(|site| site.site_id.is_some()));

    assert!(lab.has_branch("acme/api", "lab/demo"));
    assert!(lab.has_branch("acme/suite", "lab/demo"));
    assert_eq!(lab.certificates(), ["api-demo.example.dev"]);

    let mut deploys = lab.deploys();
    deploys.sort();
    assert_eq!(deploys, ["api-demo.example.dev", "suite-demo.example.dev"]);

    processes.assert_ran("sudo -n /usr/local/sbin/preview-environments-zfs create demo app forge");

    Ok(())
}

#[laravel::test]
async fn setting_up_waits_for_sites_that_take_a_while(app: Application) -> laravel::Result<()> {
    let (_http, lab) = support::fake_lab();
    let _processes = process::fake().with(support::ZFS_HELPER, "").prevent_stray_processes();
    let environment = support::planned_environment("demo", EnvironmentStatus::Creating).await;

    lab.slow_installs(1);

    let run = app
        .workflow(CreateEnvironment {
            environment_id: environment.id,
        })
        .await;

    run.assert_retrying("Wait for the api site");
    assert!(lab.deploys().is_empty());

    app.travel(10.seconds());
    run.advance().await;

    run.assert_completed();
    assert_eq!(
        Environment::find_or_fail(environment.id).await?.status,
        EnvironmentStatus::Ready
    );

    Ok(())
}

#[laravel::test]
async fn each_site_gets_its_own_settings(app: Application) {
    let (_http, lab) = support::fake_lab();
    let _processes = process::fake().with(support::ZFS_HELPER, "").prevent_stray_processes();

    set_up(&app, &lab).await;

    let api = lab.env_of("api-demo.example.dev");
    let value = |key: &str| env_file::get(&api, key).unwrap_or_default();

    assert_eq!(value("APP_URL"), "https://api-demo.example.dev");
    assert_eq!(value("APP_ENV"), "staging");
    assert_eq!(value("FRONTEND_URL"), "http://suite-demo.example.dev");
    assert_eq!(
        value("SANCTUM_STATEFUL_DOMAINS"),
        "suite-demo.example.dev,api-demo.example.dev"
    );
    assert_eq!(value("SESSION_DOMAIN"), ".example.dev");
    assert_eq!(value("CACHE_PREFIX"), "demo_");
    assert_eq!(value("DB_HOST"), "localhost");
    assert_eq!(value("DB_SOCKET"), "/run/preview-environments/demo/mysqld.sock");
    assert_eq!(value("DB_DATABASE"), "app");
    assert_eq!(value("DB_USERNAME"), "forge");
    assert_eq!(value("REDIS_DB"), "2");
    assert_eq!(value("REDIS_CACHE_DB"), "3");
    assert_eq!(value("PREVIEW_ENVIRONMENT"), "demo");
    assert!(value("APP_KEY").starts_with("base64:"));
    assert_ne!(
        value("APP_KEY"),
        env_file::get(support::API_TEMPLATE_ENV, "APP_KEY").unwrap()
    );

    let suite = lab.env_of("suite-demo.example.dev");

    assert_eq!(
        env_file::get(&suite, "VITE_API_URL").as_deref(),
        Some("https://api-demo.example.dev")
    );
    assert!(!env_file::has(&suite, "DB_DATABASE"));
    assert!(!env_file::has(&suite, "REDIS_DB"));

    assert_eq!(
        lab.script_of("api-demo.example.dev"),
        "cd /home/forge/api-demo.example.dev\ngit pull origin $FORGE_SITE_BRANCH\nphp artisan migrate --force\n"
    );
}

#[laravel::test]
async fn sites_are_made_like_their_template(app: Application) {
    let (_http, lab) = support::fake_lab();
    let _processes = process::fake().with(support::ZFS_HELPER, "").prevent_stray_processes();

    set_up(&app, &lab).await;

    let api = lab.site_named("api-demo.example.dev").expect("the api site exists");
    assert_eq!(api.site_type, "laravel");
    assert_eq!(api.php_version, "php85");
    assert_eq!(api.root_directory, "/");
    assert_eq!(api.web_directory, "/public");
    assert!(api.zero_downtime);

    let suite = lab.site_named("suite-demo.example.dev").expect("the suite site exists");
    assert_eq!(suite.site_type, "other");
    assert_eq!(suite.php_version, "php84");
    assert_eq!(suite.root_directory, "/");
    assert_eq!(suite.web_directory, "/dist");
    assert!(!suite.zero_downtime);
}

#[laravel::test]
async fn template_sites_are_never_changed(app: Application) {
    let (_http, lab) = support::fake_lab();
    let _processes = process::fake().with(support::ZFS_HELPER, "").prevent_stray_processes();

    set_up(&app, &lab).await;

    assert_eq!(lab.env_of("api.example.dev"), support::API_TEMPLATE_ENV);
    assert_eq!(lab.script_of("api.example.dev"), support::API_DEPLOY_SCRIPT);
    assert_eq!(lab.env_of("suite.example.dev"), support::SUITE_TEMPLATE_ENV);
}

#[laravel::test]
async fn redeploying_keeps_the_app_key(app: Application) {
    let (_http, lab) = support::fake_lab();
    let _processes = process::fake().with(support::ZFS_HELPER, "").prevent_stray_processes();

    let environment = set_up(&app, &lab).await;
    let key = env_file::get(&lab.env_of("api-demo.example.dev"), "APP_KEY");

    app.workflow(RedeployEnvironment {
        environment_id: environment.id,
    })
    .await
    .assert_completed();

    assert_eq!(env_file::get(&lab.env_of("api-demo.example.dev"), "APP_KEY"), key);
    assert_eq!(lab.deploys().len(), 4);
}

#[laravel::test]
async fn a_failed_deploy_needs_attention(app: Application) -> laravel::Result<()> {
    let (_http, lab) = support::fake_lab();
    let _processes = process::fake().with(support::ZFS_HELPER, "").prevent_stray_processes();
    let environment = support::planned_environment("demo", EnvironmentStatus::Creating).await;

    lab.fail_deploys();

    app.workflow(CreateEnvironment {
        environment_id: environment.id,
    })
    .await
    .assert_failed();

    let environment = Environment::find_or_fail(environment.id).await?;

    assert_eq!(environment.status, EnvironmentStatus::Failed);
    assert!(environment.failure.unwrap_or_default().contains("deploy failed"));

    Ok(())
}

#[laravel::test]
async fn deleting_removes_sites_branches_and_the_database(app: Application) -> laravel::Result<()> {
    let (_http, lab) = support::fake_lab();
    let processes = process::fake().with(support::ZFS_HELPER, "").prevent_stray_processes();
    let environment = set_up(&app, &lab).await;

    create!(SavePoint::factory() { environment: &environment }).await?;
    lab.set_ahead("acme/api", "lab/demo", 2);

    app.workflow(DeleteEnvironment {
        environment_id: environment.id,
        with_branches: false,
        remove_users: true,
    })
    .await
    .assert_completed();

    assert!(lab.site_named("api-demo.example.dev").is_none());
    assert!(lab.site_named("suite-demo.example.dev").is_none());
    assert!(lab.site_named("api.example.dev").is_some());
    assert!(lab.has_branch("acme/api", "lab/demo"));
    assert!(!lab.has_branch("acme/suite", "lab/demo"));
    processes.assert_ran("sudo -n /usr/local/sbin/preview-environments-zfs destroy demo");

    let environment = Environment::find_or_fail(environment.id).await?;

    assert_eq!(environment.status, EnvironmentStatus::Deleted);
    assert_eq!(environment.active_name, None);
    assert_eq!(environment.redis_first, None);
    assert!(environment.connection.is_none());
    assert!(environment.deleted_at.is_some());
    assert_eq!(
        environment.notice.as_deref(),
        Some("Kept the api branch `lab/demo` because it has 2 commits that aren't merged.")
    );
    assert_eq!(SavePoint::query().count().await?, 0);

    Ok(())
}

#[laravel::test]
async fn deleting_with_branches_removes_unmerged_work_too(app: Application) {
    let (_http, lab) = support::fake_lab();
    let _processes = process::fake().with(support::ZFS_HELPER, "").prevent_stray_processes();
    let environment = set_up(&app, &lab).await;

    lab.set_ahead("acme/api", "lab/demo", 2);

    app.workflow(DeleteEnvironment {
        environment_id: environment.id,
        with_branches: true,
        remove_users: true,
    })
    .await
    .assert_completed();

    assert!(!lab.has_branch("acme/api", "lab/demo"));
}

#[laravel::test]
async fn deleting_refuses_to_touch_a_site_that_is_not_ours(app: Application) -> laravel::Result<()> {
    let (_http, lab) = support::fake_lab();
    let _processes = process::fake().with(support::ZFS_HELPER, "").prevent_stray_processes();
    let environment = support::planned_environment("demo", EnvironmentStatus::Deleting).await;

    lab.add_site("300", "api-demo.example.dev", "forge", "deployed", "laravel");
    lab.add_site("12", "suite-demo.example.dev", "forge", "deployed", "other");

    app.workflow(DeleteEnvironment {
        environment_id: environment.id,
        with_branches: false,
        remove_users: true,
    })
    .await
    .assert_failed();

    assert!(lab.site_named("suite-demo.example.dev").is_some());

    let environment = Environment::find_or_fail(environment.id).await?;

    assert_eq!(environment.status, EnvironmentStatus::Failed);
    assert!(environment.failure.unwrap_or_default().contains("refused to delete"));

    Ok(())
}

#[laravel::test]
async fn resetting_copies_the_database_again_and_redeploys_the_api(app: Application) -> laravel::Result<()> {
    let (_http, lab) = support::fake_lab();
    let processes = process::fake().with(support::ZFS_HELPER, "").prevent_stray_processes();
    let environment = set_up(&app, &lab).await;

    create!(SavePoint::factory() { environment: &environment }).await?;

    app.workflow(ResetEnvironment {
        environment_id: environment.id,
    })
    .await
    .assert_completed();

    processes.assert_ran("sudo -n /usr/local/sbin/preview-environments-zfs reset demo app forge");
    assert_eq!(
        lab.deploys()
            .iter()
            .filter(|site| *site == "api-demo.example.dev")
            .count(),
        2
    );
    assert_eq!(
        lab.deploys()
            .iter()
            .filter(|site| *site == "suite-demo.example.dev")
            .count(),
        1
    );
    assert_eq!(SavePoint::query().count().await?, 0);
    assert_eq!(
        Environment::find_or_fail(environment.id).await?.status,
        EnvironmentStatus::Ready
    );

    Ok(())
}

#[laravel::test]
async fn save_points_can_be_made_and_gone_back_to(app: Application) -> laravel::Result<()> {
    let (_http, lab) = support::fake_lab();
    let processes = process::fake().with(support::ZFS_HELPER, "").prevent_stray_processes();
    let environment = set_up(&app, &lab).await;

    app.workflow(SaveEnvironment {
        environment_id: environment.id,
        point: "20261217-090000".into(),
        label: "Before the import".into(),
        user_id: None,
    })
    .await
    .assert_completed();

    processes.assert_ran("sudo -n /usr/local/sbin/preview-environments-zfs save demo 20261217-090000");

    let saved = SavePoint::query().first().await?.expect("the save point was recorded");
    assert_eq!(saved.label, "Before the import");

    create!(SavePoint::factory() { environment: &environment, name: "20261217-100000" }).await?;

    app.workflow(RestoreEnvironment {
        environment_id: environment.id,
        save_point_id: saved.id,
    })
    .await
    .assert_completed();

    processes.assert_ran("sudo -n /usr/local/sbin/preview-environments-zfs restore demo 20261217-090000");

    let remaining: Vec<String> = SavePoint::query()
        .get()
        .await?
        .into_iter()
        .map(|point| point.name)
        .collect();

    assert_eq!(remaining, ["20261217-090000"]);
    assert_eq!(
        Environment::find_or_fail(environment.id).await?.status,
        EnvironmentStatus::Ready
    );

    Ok(())
}

async fn change_site(environment: &Environment, key: &str, change: impl FnOnce(&mut EnvironmentSite)) -> Environment {
    let mut environment = Environment::find_or_fail(environment.id)
        .await
        .expect("the environment exists");
    let mut sites = environment.sites.to_vec();
    change(sites.iter_mut().find(|site| site.key == key).expect("the site exists"));

    update!(environment { sites }).await.expect("the sites are saved");

    environment
}

async fn with_own_user(lab: &support::FakeLab) -> Environment {
    let environment = support::planned_environment("demo", EnvironmentStatus::Deleting).await;

    lab.add_site("300", "api-demo.example.dev", "api-demo", "deployed", "laravel");
    lab.add_site("301", "suite-demo.example.dev", "forge", "deployed", "other");

    change_site(&environment, "api", |site| {
        site.isolated = true;
        site.owns_user = true;
        site.user = "api-demo".into();
    })
    .await
}

async fn delete(app: &Application, environment: &Environment, remove_users: bool) -> Environment {
    app.workflow(DeleteEnvironment {
        environment_id: environment.id,
        with_branches: false,
        remove_users,
    })
    .await
    .assert_completed();

    Environment::find_or_fail(environment.id)
        .await
        .expect("the environment exists")
}

#[laravel::test]
async fn setting_up_starts_the_same_background_work_as_the_template(app: Application) {
    let (_http, lab) = support::fake_lab();
    let _processes = process::fake().with(support::ZFS_HELPER, "").prevent_stray_processes();

    set_up(&app, &lab).await;

    assert_eq!(lab.integrations_of("api-demo.example.dev"), (true, true));
    assert_eq!(lab.integrations_of("suite-demo.example.dev"), (false, false));
    assert_eq!(lab.integrations_of("api.example.dev"), (true, true));
}

#[laravel::test]
async fn a_site_can_leave_out_background_work_its_template_has(app: Application) {
    let (_http, lab) = support::fake_lab();
    let _processes = process::fake().with(support::ZFS_HELPER, "").prevent_stray_processes();
    let environment = support::planned_environment("demo", EnvironmentStatus::Creating).await;

    change_site(&environment, "api", |site| site.scheduler = Some(false)).await;

    app.workflow(CreateEnvironment {
        environment_id: environment.id,
    })
    .await
    .assert_completed();

    assert_eq!(lab.integrations_of("api-demo.example.dev"), (true, false));
}

#[laravel::test]
async fn redeploying_follows_the_template_background_work_again(app: Application) {
    let (_http, lab) = support::fake_lab();
    let _processes = process::fake().with(support::ZFS_HELPER, "").prevent_stray_processes();
    let environment = set_up(&app, &lab).await;

    lab.set_integrations("api.example.dev", true, false);

    app.workflow(RedeployEnvironment {
        environment_id: environment.id,
    })
    .await
    .assert_completed();

    assert_eq!(lab.integrations_of("api-demo.example.dev"), (true, false));
}

#[laravel::test]
async fn deleting_stops_background_work_before_the_site_goes(app: Application) {
    let (_http, lab) = support::fake_lab();
    let _processes = process::fake().with(support::ZFS_HELPER, "").prevent_stray_processes();
    let environment = set_up(&app, &lab).await;

    delete(&app, &environment, true).await;

    let events = lab.events();
    let position = |event: &str| events.iter().position(|logged| logged == event).expect(event);

    assert!(position("stop horizon on api-demo.example.dev") < position("delete site api-demo.example.dev"));
    assert!(position("stop laravel-scheduler on api-demo.example.dev") < position("delete site api-demo.example.dev"));
    assert_eq!(lab.integrations_of("api.example.dev"), (true, true));
}

#[laravel::test]
async fn deleting_removes_the_linux_user_made_for_the_environment(app: Application) {
    let (_http, lab) = support::fake_lab();
    let _processes = process::fake().with(support::ZFS_HELPER, "").prevent_stray_processes();
    let environment = with_own_user(&lab).await;

    let environment = delete(&app, &environment, true).await;

    let removed = lab.removed_recipes();
    assert_eq!(removed.len(), 1);
    assert_eq!(removed[0].user, "root");
    assert_eq!(removed[0].servers, [serde_json::json!(100)]);
    assert!(removed[0].script.contains("user='api-demo'"));
    assert!(removed[0].script.contains("userdel"));
    assert!(lab.recipes().is_empty());
    assert_eq!(environment.status, EnvironmentStatus::Deleted);
    assert_eq!(environment.notice, None);
}

#[laravel::test]
async fn a_linux_user_is_kept_when_the_server_still_needs_it(app: Application) {
    let (_http, lab) = support::fake_lab();
    let _processes = process::fake().with(support::ZFS_HELPER, "").prevent_stray_processes();
    let environment = with_own_user(&lab).await;

    lab.recipe_output("preview-environments: kept PHP still has a pool for it\n");

    let environment = delete(&app, &environment, true).await;

    assert_eq!(
        environment.notice.as_deref(),
        Some("Kept the Linux user `api-demo` because PHP still has a pool for it.")
    );
    assert!(lab.recipes().is_empty());
}

#[laravel::test]
async fn a_linux_user_another_site_uses_is_kept(app: Application) {
    let (_http, lab) = support::fake_lab();
    let _processes = process::fake().with(support::ZFS_HELPER, "").prevent_stray_processes();
    let environment = with_own_user(&lab).await;

    lab.add_site("400", "blog.example.dev", "api-demo", "deployed", "php");

    let environment = delete(&app, &environment, true).await;

    assert_eq!(
        environment.notice.as_deref(),
        Some("Kept the Linux user `api-demo` because another site still uses it.")
    );
    assert!(lab.removed_recipes().is_empty());
}

#[laravel::test]
async fn a_linux_user_is_kept_when_forge_wont_run_recipes(app: Application) {
    let (_http, lab) = support::fake_lab();
    let _processes = process::fake().with(support::ZFS_HELPER, "").prevent_stray_processes();
    let environment = with_own_user(&lab).await;

    lab.refuse_recipes();

    let environment = delete(&app, &environment, true).await;

    assert_eq!(environment.status, EnvironmentStatus::Deleted);
    assert_eq!(
        environment.notice.as_deref(),
        Some("Kept the Linux user `api-demo` because the Forge token isn't allowed to run recipes on the server.")
    );
}

#[laravel::test]
async fn linux_users_stay_when_people_ask_to_keep_them(app: Application) {
    let (_http, lab) = support::fake_lab();
    let _processes = process::fake().with(support::ZFS_HELPER, "").prevent_stray_processes();
    let environment = with_own_user(&lab).await;

    let environment = delete(&app, &environment, false).await;

    assert_eq!(environment.status, EnvironmentStatus::Deleted);
    assert!(lab.removed_recipes().is_empty());
    assert!(lab.site_named("api-demo.example.dev").is_none());
}
