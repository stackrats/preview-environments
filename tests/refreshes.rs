mod support;

use app::actions::refreshes::{self, NotCleanable};
use app::jobs::RefreshGoldenCopy;
use app::models::{Refresh, RefreshStatus};
use app::support::refresh::CommandFailed;
use laravel::model::create;
use laravel::process::{self, ProcessFake};
use laravel::queue;
use laravel::testing::prelude::*;
use laravel::time::ZonedDateTime;

const BACKUP_COLUMNS: &str = "countries\tid\tbigint unsigned
countries\tname\tvarchar(255)
migrations\tid\tint unsigned
migrations\tmigration\tvarchar(255)
sessions\tid\tvarchar(255)
sessions\tpayload\tlongtext
users\tid\tbigint unsigned
users\tname\tvarchar(255)
users\temail\tvarchar(255)
users\tpassword\tvarchar(255)
users\tremember_token\tvarchar(100)
";

fn with_cleaning_elsewhere() -> Application {
    app::testing::configure()
        .with_env("PREVIEW_CONFIG", "tests/fixtures/clean-elsewhere.toml")
        .create()
}

fn lab_commands(columns: &str) -> ProcessFake {
    process::fake()
        .with(
            "sudo -n /usr/local/sbin/preview-environments-zfs golden-close app",
            "tank/golden@20261218-140000\n",
        )
        .with(support::ZFS_HELPER, "")
        .with(support::CLEANING_HELPER, "")
        .with("*information_schema.COLUMNS*", columns)
        .with("*information_schema.TRIGGERS*", "")
        .with("mariadb *", "")
        .with("bash -o pipefail -c *", "")
        .with("ssh *", "")
        .prevent_stray_processes()
}

fn assert_ran_in_turn(processes: &ProcessFake, steps: &[&str]) {
    let ran: Vec<String> = processes
        .ran()
        .iter()
        .map(|process| process.command().to_owned())
        .collect();
    let mut from = 0;

    for step in steps {
        let found = ran[from..]
            .iter()
            .position(|command| command.contains(step))
            .unwrap_or_else(|| panic!("expected `{step}` to run after the steps before it; ran: {ran:#?}"));

        from += found + 1;
    }
}

async fn refreshing(server: &str) -> Refresh {
    create!(Refresh::factory() { server: server })
        .await
        .expect("the refresh is saved")
}

#[laravel::test]
async fn a_refresh_cleans_the_backup_before_it_reaches_the_golden_copy(app: Application) -> laravel::Result<()> {
    let processes = lab_commands(BACKUP_COLUMNS);
    let refresh = refreshing("lab").await;

    app.job(RefreshGoldenCopy { refresh_id: refresh.id })
        .await
        .assert_succeeded();

    assert_ran_in_turn(
        &processes,
        &[
            "sudo -n /usr/local/sbin/preview-environments-cleaning open mariadb app",
            "cat /backups/latest.sql",
            "information_schema.COLUMNS",
            "information_schema.TRIGGERS",
            "sudo -n /usr/local/sbin/preview-environments-zfs golden-open app",
            "mariadb-dump --no-defaults --single-transaction",
            "sudo -n /usr/local/sbin/preview-environments-cleaning close",
            "sudo -n /usr/local/sbin/preview-environments-zfs golden-close app",
            "sudo -n /usr/local/sbin/preview-environments-zfs prune",
        ],
    );

    processes.assert_ran_where(|process| {
        let statements = String::from_utf8_lossy(process.input().unwrap_or_default()).into_owned();

        process.program() == "mariadb"
            && process.arguments().last().is_some_and(|database| database == "app")
            && statements.contains("TRUNCATE TABLE `sessions`;")
            && statements.contains("UPDATE `users` SET ")
            && statements.contains("CONCAT('person-', `id`, '@example.test')")
            && !statements.contains("`countries`")
    });

    processes.assert_ran_where(|process| {
        let arguments = process.arguments();

        process.program() == "bash"
            && arguments[5]
                == "mariadb-dump --no-defaults --single-transaction --routines --hex-blob \
                    --socket=/run/preview-environments-cleaning/mysqld.sock app"
            && arguments[6..]
                == [
                    "mariadb",
                    "--no-defaults",
                    "--socket=/run/preview-environments/_golden/mysqld.sock",
                    "--max-allowed-packet=1G",
                    "app",
                ]
    });

    let refresh = Refresh::find_or_fail(refresh.id).await?;

    assert_eq!(refresh.status, RefreshStatus::Finished);
    assert_eq!(refresh.snapshot.as_deref(), Some("tank/golden@20261218-140000"));
    assert!(refresh.finished_at.is_some());

    Ok(())
}

#[laravel::test]
async fn a_backup_with_columns_nobody_has_cleaned_never_reaches_the_golden_copy(app: Application) {
    let processes = lab_commands(&format!(
        "{BACKUP_COLUMNS}users\tmobile\tvarchar(20)\ninvoices\tid\tbigint\n"
    ));
    let refresh = refreshing("lab").await;

    app.job(RefreshGoldenCopy { refresh_id: refresh.id })
        .await
        .assert_failed_with::<NotCleanable>();

    processes
        .assert_not_ran("sudo -n /usr/local/sbin/preview-environments-zfs golden-open app")
        .assert_not_ran("sudo -n /usr/local/sbin/preview-environments-zfs golden-close app");

    assert!(
        !processes.ran().iter().any(|process| process.input().is_some()),
        "nothing should have been cleaned"
    );
}

#[laravel::test]
async fn a_failed_refresh_closes_the_cleaning_room_and_puts_the_golden_copy_back(
    _app: Application,
) -> laravel::Result<()> {
    let processes = process::fake()
        .with(support::ZFS_HELPER, "")
        .with(support::CLEANING_HELPER, "")
        .prevent_stray_processes();
    let refresh = refreshing("lab").await;

    RefreshGoldenCopy { refresh_id: refresh.id }
        .failed(&laravel::Error::msg(
            "couldn't copy the cleaned data into the golden copy: Got error: 2002",
        ))
        .await?;

    let refresh = Refresh::find_or_fail(refresh.id).await?;

    assert_eq!(refresh.status, RefreshStatus::Failed);
    assert_eq!(refresh.step, None);
    assert!(refresh.failure.unwrap_or_default().contains("Got error: 2002"));
    processes
        .assert_ran("sudo -n /usr/local/sbin/preview-environments-cleaning close")
        .assert_ran("sudo -n /usr/local/sbin/preview-environments-zfs golden-abort");

    Ok(())
}

#[laravel::test]
async fn a_failed_copy_is_tried_again(app: Application) {
    let _processes = process::fake()
        .with(support::ZFS_HELPER, "")
        .with(support::CLEANING_HELPER, "")
        .with("*information_schema.COLUMNS*", BACKUP_COLUMNS)
        .with("*information_schema.TRIGGERS*", "")
        .with("mariadb *", "")
        .with("*cat /backups/latest.sql*", "")
        .with(
            "bash -o pipefail -c *",
            process::result()
                .error_output("mariadb-dump: Got error: 2002\n")
                .exit_code(2),
        )
        .prevent_stray_processes();
    let refresh = refreshing("lab").await;

    app.job(RefreshGoldenCopy { refresh_id: refresh.id })
        .await
        .assert_failed_with::<CommandFailed>();
}

#[laravel::test(app = with_cleaning_elsewhere)]
async fn a_cleaning_server_does_the_cleaning_over_ssh(app: Application) -> laravel::Result<()> {
    let processes = lab_commands(BACKUP_COLUMNS);
    let refresh = refreshing("lab").await;

    app.job(RefreshGoldenCopy { refresh_id: refresh.id })
        .await
        .assert_succeeded();

    let on_cleaner = |remote: &'static str| {
        move |process: &process::Invocation| {
            process.program() == "ssh"
                && process.arguments()
                    == [
                        "-o",
                        "BatchMode=yes",
                        "-o",
                        "ConnectTimeout=30",
                        "--",
                        "preview@cleaner.example.dev",
                        remote,
                    ]
        }
    };

    processes
        .assert_ran_where(on_cleaner(
            "sudo -n /usr/local/sbin/preview-environments-cleaning open mariadb app",
        ))
        .assert_ran_where(on_cleaner(
            r#"bash -o pipefail -c 'eval "$1" | "${@:2}"' bash 'cat /backups/latest.sql' mariadb --no-defaults --socket=/run/preview-environments-cleaning/mysqld.sock --max-allowed-packet=1G app"#,
        ))
        .assert_ran_where(on_cleaner("sudo -n /usr/local/sbin/preview-environments-cleaning close"))
        .assert_ran_where(|process| {
            process.program() == "bash"
                && process.arguments().get(5).is_some_and(|source| {
                    source
                        == "ssh -o BatchMode=yes -o ConnectTimeout=30 -- preview@cleaner.example.dev \
                            'mariadb-dump --no-defaults --single-transaction --routines --hex-blob \
                            --socket=/run/preview-environments-cleaning/mysqld.sock app'"
                })
        })
        .assert_not_ran("sudo -n /usr/local/sbin/preview-environments-cleaning open mariadb app");

    assert!(
        processes
            .ran()
            .iter()
            .filter(|process| process.program() == "mariadb")
            .all(|process| process.input().is_none()),
        "the cleaning statements should only go to the cleaning server"
    );

    Ok(())
}

#[laravel::test(app = with_cleaning_elsewhere)]
async fn a_backup_that_is_already_clean_goes_straight_into_the_golden_copy(app: Application) -> laravel::Result<()> {
    let processes = process::fake()
        .with(
            "sudo -n /usr/local/sbin/preview-environments-zfs golden-close app",
            "tank/spare-golden@20261218-140000\n",
        )
        .with(support::ZFS_HELPER, "")
        .with("bash -o pipefail -c *", "")
        .prevent_stray_processes();
    let refresh = refreshing("spare").await;

    app.job(RefreshGoldenCopy { refresh_id: refresh.id })
        .await
        .assert_succeeded();

    assert_ran_in_turn(
        &processes,
        &[
            "sudo -n /usr/local/sbin/preview-environments-zfs golden-open app",
            "aws s3 cp s3://acme-backups/cleaned.sql -",
            "sudo -n /usr/local/sbin/preview-environments-zfs golden-close app",
            "sudo -n /usr/local/sbin/preview-environments-zfs prune",
        ],
    );
    assert_eq!(processes.ran().len(), 4);
    assert_eq!(
        Refresh::find_or_fail(refresh.id).await?.snapshot.as_deref(),
        Some("tank/spare-golden@20261218-140000")
    );

    Ok(())
}

#[laravel::test]
async fn people_can_refresh_the_golden_copy_from_the_servers_screen(app: Application) -> laravel::Result<()> {
    let queue = queue::fake();
    let user = support::person().await;

    app.post("/servers/lab/refreshes")
        .acting_as(&user)
        .await
        .assert_redirect()
        .assert_session_has("status", "Refreshing the golden copy. This can take a while.");

    let refresh = refreshes::latest("lab").await?.expect("the refresh was saved");

    assert_eq!(refresh.status, RefreshStatus::Running);
    assert_eq!(refresh.user_id, Some(user.id));
    queue.assert_pushed_where::<RefreshGoldenCopy>(|job| job.refresh_id == refresh.id && job.queue() == "refreshes");

    Ok(())
}

#[laravel::test]
async fn only_one_refresh_runs_at_a_time(app: Application) -> laravel::Result<()> {
    let queue = queue::fake();
    let user = support::person().await;
    refreshing("lab").await;

    app.post("/servers/lab/refreshes")
        .acting_as(&user)
        .await
        .assert_invalid_messages(&[("server", "already being refreshed")]);

    app.post("/servers/nowhere/refreshes")
        .acting_as(&user)
        .await
        .assert_invalid_messages(&[("server", "no lab server called nowhere")]);

    queue.assert_nothing_pushed();

    app.travel(27.hours());

    app.post("/servers/lab/refreshes")
        .acting_as(&user)
        .await
        .assert_redirect();

    queue.assert_pushed_times::<RefreshGoldenCopy>(1);

    Ok(())
}

#[laravel::test]
async fn the_servers_screen_shows_how_the_golden_copy_is_kept_fresh(app: Application) -> laravel::Result<()> {
    let user = support::person().await;
    create!(Refresh::factory() {
        status: RefreshStatus::Finished,
        snapshot: Some("tank/golden@20261218-140000".to_owned()),
    })
    .await?;

    app.get("/servers")
        .acting_as(&user)
        .await
        .assert_ok()
        .assert_inertia()
        .component("Servers/Index")
        .equals(
            "servers.0.golden_copy.schedule",
            "Every night at 03:00 (Pacific/Auckland)",
        )
        .equals(
            "servers.0.golden_copy.cleaned",
            "Cleaned on this server, in a private database the sites can't reach",
        )
        .equals("servers.0.golden_copy.latest.status", "finished")
        .equals("servers.0.golden_copy.latest.snapshot", "tank/golden@20261218-140000");

    Ok(())
}

#[laravel::test]
async fn the_golden_copy_refreshes_itself_at_the_set_time(app: Application) -> laravel::Result<()> {
    let queue = queue::fake();

    app.travel_to("2026-12-18T03:01:00+13:00[Pacific/Auckland]".parse::<ZonedDateTime>()?);
    refreshes::start_due().await?;
    queue.assert_nothing_pushed();

    app.travel_to("2026-12-19T03:00:00+13:00[Pacific/Auckland]".parse::<ZonedDateTime>()?);
    refreshes::start_due().await?;

    let refresh = refreshes::latest("lab").await?.expect("the refresh was saved");

    assert_eq!(refresh.user_id, None);
    queue.assert_pushed_times::<RefreshGoldenCopy>(1);

    Ok(())
}

#[laravel::test]
async fn the_golden_copy_can_be_refreshed_from_the_command_line(app: Application) {
    let queue = queue::fake();

    app.command("preview:refresh")
        .await
        .assert_successful()
        .assert_error_output_contains("Refreshing lab's golden copy.");

    app.command("preview:refresh lab")
        .await
        .assert_failed()
        .assert_error_output_contains("already being refreshed");

    queue.assert_pushed_times::<RefreshGoldenCopy>(1);
}
