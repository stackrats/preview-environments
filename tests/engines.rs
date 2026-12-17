mod support;

use app::actions::refreshes::NotCleanable;
use app::config::preview;
use app::jobs::RefreshGoldenCopy;
use app::models::{Refresh, RefreshStatus};
use app::support::database;
use laravel::model::create;
use laravel::process::{self, ProcessFake};
use laravel::testing::prelude::*;

const POSTGRESQL_COLUMNS: &str = "countries\tid\tbigint
countries\tname\tcharacter varying(255)
migrations\tid\tinteger
migrations\tmigration\tcharacter varying(255)
orders\tid\tbigint
orders\tsession_id\tcharacter varying(255)
sessions\tid\tcharacter varying(255)
sessions\tpayload\ttext
users\tid\tbigint
users\tname\tcharacter varying(255)
users\temail\tcharacter varying(255)
users\tpassword\tcharacter varying(255)
users\tremember_token\tcharacter varying(100)
";

const MYSQL_COLUMNS: &str = "countries\tid\tbigint unsigned
countries\tname\tvarchar(255)
sessions\tid\tvarchar(255)
sessions\tpayload\tlongtext
users\tid\tbigint unsigned
users\tname\tvarchar(255)
users\temail\tvarchar(255)
users\tpassword\tvarchar(255)
users\tremember_token\tvarchar(100)
";

fn with_engines() -> Application {
    app::testing::configure()
        .with_env("PREVIEW_CONFIG", "tests/fixtures/engines.toml")
        .create()
}

fn postgresql_commands(foreign_keys: &str) -> ProcessFake {
    process::fake()
        .with(
            "sudo -n /usr/local/sbin/preview-environments-zfs golden-close app",
            "tank/golden@20261218-140000\n",
        )
        .with(support::ZFS_HELPER, "")
        .with(support::CLEANING_HELPER, "")
        .with("*pg_constraint*", foreign_keys)
        .with("*pg_trigger*", "")
        .with("*pg_attribute*", POSTGRESQL_COLUMNS)
        .with("psql *", "")
        .with("bash -o pipefail -c *", "")
        .prevent_stray_processes()
}

async fn refreshing(server: &str) -> Refresh {
    create!(Refresh::factory() { server: server })
        .await
        .expect("the refresh is saved")
}

fn variables_of(connection: &database::Connection) -> Vec<(String, String)> {
    connection.variables("forge")
}

fn value<'a>(variables: &'a [(String, String)], key: &str) -> Option<&'a str> {
    variables
        .iter()
        .find(|(name, _)| name == key)
        .map(|(_, value)| value.as_str())
}

#[laravel::test(app = with_engines)]
async fn postgresql_sites_connect_through_the_socket_folder(_app: Application) -> laravel::Result<()> {
    let processes = process::fake().with(support::ZFS_HELPER, "").prevent_stray_processes();
    let server = preview::preview()?
        .server("postgres")
        .cloned()
        .expect("the server is set up");
    let driver = database::for_server(&server)?;

    driver.check().await?;
    let variables = variables_of(&driver.create("demo", &["forge".to_owned()]).await?);

    assert_eq!(value(&variables, "DB_HOST"), Some("/run/preview-environments/demo"));
    assert_eq!(value(&variables, "DB_PORT"), Some("5432"));
    assert_eq!(value(&variables, "DB_DATABASE"), Some("app"));
    assert_eq!(value(&variables, "DB_USERNAME"), Some("forge"));
    assert_eq!(value(&variables, "DB_SOCKET"), None);
    processes
        .assert_ran("sudo -n /usr/local/sbin/preview-environments-zfs check postgresql")
        .assert_ran("sudo -n /usr/local/sbin/preview-environments-zfs create demo app forge");

    Ok(())
}

#[laravel::test(app = with_engines)]
async fn mysql_sites_connect_through_a_socket(_app: Application) -> laravel::Result<()> {
    let processes = process::fake().with(support::ZFS_HELPER, "").prevent_stray_processes();
    let server = preview::preview()?
        .server("mysql")
        .cloned()
        .expect("the server is set up");
    let driver = database::for_server(&server)?;

    driver.check().await?;
    let variables = variables_of(&driver.create("demo", &["forge".to_owned()]).await?);

    assert_eq!(value(&variables, "DB_HOST"), Some("localhost"));
    assert_eq!(
        value(&variables, "DB_SOCKET"),
        Some("/run/preview-environments/demo/mysqld.sock")
    );
    processes.assert_ran("sudo -n /usr/local/sbin/preview-environments-zfs check mysql");

    Ok(())
}

#[laravel::test(app = with_engines)]
async fn a_postgresql_refresh_uses_postgresql_tools(app: Application) -> laravel::Result<()> {
    let processes = postgresql_commands("orders\tsession_id\tusers\n");
    let refresh = refreshing("postgres").await;

    app.job(RefreshGoldenCopy { refresh_id: refresh.id })
        .await
        .assert_succeeded();

    processes
        .assert_ran("sudo -n /usr/local/sbin/preview-environments-cleaning open postgresql app")
        .assert_ran_where(|process| {
            let arguments = process.arguments();

            process.program() == "psql"
                && arguments.iter().any(|argument| argument == "--tuples-only")
                && arguments.iter().any(|argument| argument == "--field-separator=\t")
                && arguments
                    .iter()
                    .any(|argument| argument == "--host=/run/preview-environments-cleaning")
        })
        .assert_ran_where(|process| {
            let statements = String::from_utf8_lossy(process.input().unwrap_or_default()).into_owned();

            process.program() == "psql"
                && statements.starts_with("SET session_replication_role = replica;\n")
                && statements.contains("DELETE FROM \"sessions\";")
                && statements.contains("CAST(CONCAT('person-', \"id\", '@example.test') AS character varying(255))")
                && !statements.contains("\"countries\"")
        })
        .assert_ran_where(|process| {
            let arguments = process.arguments();

            process.program() == "bash"
                && arguments[5]
                    == "pg_dump --no-owner --no-privileges --no-blobs --host=/run/preview-environments-cleaning \
                        --port=5432 --dbname=app"
                && arguments[6..]
                    == [
                        "psql",
                        "--no-psqlrc",
                        "--quiet",
                        "--set=ON_ERROR_STOP=1",
                        "--host=/run/preview-environments/_golden",
                        "--port=5432",
                        "--dbname=app",
                        "--output=/dev/null",
                    ]
        });

    assert_eq!(Refresh::find_or_fail(refresh.id).await?.status, RefreshStatus::Finished);

    Ok(())
}

#[laravel::test(app = with_engines)]
async fn postgresql_rows_left_pointing_at_an_emptied_table_stop_the_refresh(app: Application) {
    let processes = postgresql_commands("orders\tsession_id\tsessions\n");
    let refresh = refreshing("postgres").await;

    app.job(RefreshGoldenCopy { refresh_id: refresh.id })
        .await
        .assert_failed_with::<NotCleanable>();

    processes.assert_not_ran("sudo -n /usr/local/sbin/preview-environments-zfs golden-open app");
    assert!(
        !processes.ran().iter().any(|process| process.input().is_some()),
        "nothing should have been cleaned"
    );
}

#[laravel::test(app = with_engines)]
async fn a_mysql_refresh_uses_mysql_tools(app: Application) {
    let processes = process::fake()
        .with(
            "sudo -n /usr/local/sbin/preview-environments-zfs golden-close app",
            "tank/golden@20261218-140000\n",
        )
        .with(support::ZFS_HELPER, "")
        .with(support::CLEANING_HELPER, "")
        .with("*information_schema.COLUMNS*", MYSQL_COLUMNS)
        .with("*information_schema.TRIGGERS*", "")
        .with("mysql *", "")
        .with("bash -o pipefail -c *", "")
        .prevent_stray_processes();
    let refresh = refreshing("mysql").await;

    app.job(RefreshGoldenCopy { refresh_id: refresh.id })
        .await
        .assert_succeeded();

    processes
        .assert_ran("sudo -n /usr/local/sbin/preview-environments-cleaning open mysql app")
        .assert_ran_where(|process| {
            let statements = String::from_utf8_lossy(process.input().unwrap_or_default()).into_owned();

            process.program() == "mysql"
                && statements.contains("TRUNCATE TABLE `sessions`;")
                && statements.contains("CONCAT('person-', `id`, '@example.test')")
        })
        .assert_ran_where(|process| {
            let arguments = process.arguments();

            process.program() == "bash"
                && arguments[5]
                    == "mysqldump --no-defaults --single-transaction --routines --hex-blob --set-gtid-purged=OFF \
                        --no-tablespaces --socket=/run/preview-environments-cleaning/mysqld.sock app"
                && arguments[6..]
                    == [
                        "mysql",
                        "--no-defaults",
                        "--socket=/run/preview-environments/_golden/mysqld.sock",
                        "--max-allowed-packet=1G",
                        "app",
                    ]
        });
}

const SQLITE_COLUMNS: &str = "countries\tid\tINTEGER
countries\tname\tvarchar
sessions\tid\tvarchar
sessions\tpayload\ttext
users\tid\tINTEGER
users\tname\tvarchar
users\temail\tvarchar
users\tpassword\tvarchar
users\tremember_token\tvarchar
";

#[laravel::test(app = with_engines)]
async fn sqlite_sites_are_given_the_database_file(_app: Application) -> laravel::Result<()> {
    let processes = process::fake().with(support::ZFS_HELPER, "").prevent_stray_processes();
    let server = preview::preview()?
        .server("sqlite")
        .cloned()
        .expect("the server is set up");
    let driver = database::for_server(&server)?;

    driver.check().await?;
    let variables = variables_of(&driver.create("demo", &["forge".to_owned()]).await?);

    assert_eq!(
        variables,
        vec![(
            "DB_DATABASE".to_owned(),
            "/var/lib/preview-environments/demo/database.sqlite".to_owned()
        )]
    );
    processes
        .assert_ran("sudo -n /usr/local/sbin/preview-environments-zfs check sqlite")
        .assert_ran("sudo -n /usr/local/sbin/preview-environments-zfs create demo database forge");

    Ok(())
}

#[laravel::test(app = with_engines)]
async fn a_sqlite_refresh_uses_sqlite_tools(app: Application) -> laravel::Result<()> {
    let processes = process::fake()
        .with(
            "sudo -n /usr/local/sbin/preview-environments-zfs golden-close database",
            "tank/golden@20261218-140000\n",
        )
        .with(support::ZFS_HELPER, "")
        .with(support::CLEANING_HELPER, "/var/lib/preview-environments-cleaning\n")
        .with("*pragma_table_info*", SQLITE_COLUMNS)
        .with("*tbl_name*", "")
        .with("sqlite3 *", "")
        .with("bash -o pipefail -c *", "")
        .prevent_stray_processes();
    let refresh = refreshing("sqlite").await;

    app.job(RefreshGoldenCopy { refresh_id: refresh.id })
        .await
        .assert_succeeded();

    processes
        .assert_ran("sudo -n /usr/local/sbin/preview-environments-cleaning open sqlite database")
        .assert_ran_where(|process| {
            let arguments = process.arguments();

            process.program() == "sqlite3"
                && arguments.iter().any(|argument| argument == "-separator")
                && arguments.iter().any(|argument| argument == "\t")
                && arguments
                    .iter()
                    .any(|argument| argument == "/var/lib/preview-environments-cleaning/database.sqlite")
        })
        .assert_ran_where(|process| {
            let statements = String::from_utf8_lossy(process.input().unwrap_or_default()).into_owned();

            process.program() == "sqlite3"
                && process.arguments() == ["-bail", "/var/lib/preview-environments-cleaning/database.sqlite"]
                && statements.starts_with("PRAGMA foreign_keys = OFF;\n")
                && statements.contains("DELETE FROM \"sessions\";")
                && statements.contains("'person-' || \"id\" || '@example.test'")
        })
        .assert_ran_where(|process| {
            let arguments = process.arguments();

            process.program() == "bash"
                && arguments[5] == "sqlite3 -bail /var/lib/preview-environments-cleaning/database.sqlite .dump"
                && arguments[6..]
                    == [
                        "sqlite3",
                        "-bail",
                        "/var/lib/preview-environments/_golden/database.sqlite",
                    ]
        });

    assert_eq!(Refresh::find_or_fail(refresh.id).await?.status, RefreshStatus::Finished);

    Ok(())
}
