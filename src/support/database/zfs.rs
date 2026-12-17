use async_trait::async_trait;
use laravel::process::Process;
use laravel::time::{Span, ToSpan, tz};
use serde::Deserialize;

use super::{Connection, DatabaseDriver, Engine};
use crate::config::preview::Server;
use crate::support::placeholders;

pub struct Zfs {
    engine: Engine,
    helper: String,
    database: String,
    socket: String,
    refresh: Option<Refresh>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ZfsSettings {
    database: String,
    #[serde(default = "default_helper")]
    helper: String,
    socket: Option<String>,
    refresh: Option<Refresh>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Refresh {
    pub backup: String,
    pub at: Option<String>,
    #[serde(default = "default_timezone")]
    pub timezone: String,
    pub clean_on: Option<String>,
    #[serde(default)]
    pub already_clean: bool,
    #[serde(default = "default_cleaning_helper")]
    pub cleaning_helper: String,
    pub cleaning_socket: Option<String>,
}

impl Refresh {
    pub fn is_due(&self) -> laravel::Result<bool> {
        let Some(at) = &self.at else {
            return Ok(false);
        };

        Ok(laravel::now().in_tz(&self.timezone)?.strftime("%H:%M").to_string() == *at)
    }

    fn validate(&self) -> Result<(), String> {
        if self.backup.trim().is_empty() {
            return Err("`refresh.backup` must be a command that prints the newest backup as SQL".into());
        }

        if let Some(at) = &self.at
            && !is_time_of_day(at)
        {
            return Err(format!("`refresh.at` is `{at}`; use a 24-hour time such as \"03:00\""));
        }

        if tz::TimeZone::get(&self.timezone).is_err() {
            return Err(format!(
                "`refresh.timezone` is `{}`, which isn't a time zone such as \"Pacific/Auckland\"",
                self.timezone
            ));
        }

        if let Some(host) = &self.clean_on
            && (host.starts_with('-')
                || host.is_empty()
                || !host
                    .chars()
                    .all(|character| character.is_ascii_alphanumeric() || matches!(character, '.' | '-' | '_' | '@')))
        {
            return Err(format!(
                "`refresh.clean_on` is `{host}`; use an SSH destination such as \"preview@cleaner.example.com\""
            ));
        }

        if !self.cleaning_helper.starts_with('/')
            || self
                .cleaning_socket
                .as_ref()
                .is_some_and(|socket| !socket.starts_with('/'))
        {
            return Err("`refresh.cleaning_helper` and `refresh.cleaning_socket` must be full paths".into());
        }

        Ok(())
    }
}

#[derive(Debug, thiserror::Error)]
#[error("the database helper couldn't {action}: {output}")]
struct HelperFailed {
    action: String,
    output: String,
}

impl Zfs {
    pub fn from_server(server: &Server) -> Result<Self, String> {
        let settings: ZfsSettings = toml::Value::Table(server.database.options.clone())
            .try_into()
            .map_err(|error: toml::de::Error| error.message().to_owned())?;
        let engine = Engine::parse(&server.database.engine)?;
        let socket = settings.socket.unwrap_or_else(|| engine.socket().to_owned());

        if !socket.contains("{name}") {
            return Err("`socket` needs {name} in it".into());
        }

        if !settings.helper.starts_with('/') {
            return Err("`helper` must be a full path".into());
        }

        if !is_database_name(&settings.database) {
            return Err("`database` uses letters, numbers and `_`".into());
        }

        if let Some(refresh) = &settings.refresh {
            refresh.validate()?;
        }

        Ok(Self {
            engine,
            helper: settings.helper,
            database: settings.database,
            socket,
            refresh: settings.refresh,
        })
    }

    pub fn engine(&self) -> Engine {
        self.engine
    }

    pub fn database(&self) -> &str {
        &self.database
    }

    pub fn refresh(&self) -> Option<&Refresh> {
        self.refresh.as_ref()
    }

    pub fn golden_socket(&self) -> String {
        placeholders::expand(&self.socket, &[("name".to_owned(), "_golden".to_owned())].into())
    }

    pub async fn open_golden(&self) -> laravel::Result<()> {
        self.run_within("golden-open", &[&self.database], 15.minutes())
            .await
            .map(drop)
    }

    pub async fn save_golden(&self) -> laravel::Result<String> {
        self.run_within("golden-close", &[&self.database], 15.minutes()).await
    }

    pub async fn abort_golden(&self) -> laravel::Result<()> {
        self.run_within("golden-abort", &[], 15.minutes()).await.map(drop)
    }

    async fn run(&self, action: &str, arguments: &[&str]) -> laravel::Result<String> {
        self.run_within(action, arguments, 5.minutes()).await
    }

    async fn run_within(&self, action: &str, arguments: &[&str], timeout: Span) -> laravel::Result<String> {
        let mut command = vec!["sudo", "-n", self.helper.as_str(), action];
        command.extend_from_slice(arguments);

        let result = Process::new(command).timeout(timeout).run().await?;

        if result.failed() {
            let output = format!("{}{}", result.error_output(), result.output());

            return Err(HelperFailed {
                action: action.to_owned(),
                output: output.trim().chars().take(500).collect(),
            }
            .into());
        }

        Ok(result.output().trim().to_owned())
    }
}

#[async_trait]
impl DatabaseDriver for Zfs {
    fn supports_save_points(&self) -> bool {
        true
    }

    async fn check(&self) -> laravel::Result<String> {
        self.run("check", &[self.engine.name()]).await
    }

    async fn create(&self, environment: &str, users: &[String]) -> laravel::Result<Connection> {
        let mut arguments = vec![environment, self.database.as_str()];
        arguments.extend(users.iter().map(String::as_str));

        self.run("create", &arguments).await?;

        let socket = placeholders::expand(&self.socket, &[("name".to_owned(), environment.to_owned())].into());

        Ok(self.engine.connection(socket, &self.database))
    }

    async fn is_ready(&self, _environment: &str) -> laravel::Result<bool> {
        Ok(true)
    }

    async fn reset(&self, environment: &str, users: &[String]) -> laravel::Result<()> {
        let mut arguments = vec![environment, self.database.as_str()];
        arguments.extend(users.iter().map(String::as_str));

        self.run("reset", &arguments).await.map(drop)
    }

    async fn save(&self, environment: &str, point: &str) -> laravel::Result<()> {
        self.run("save", &[environment, point]).await.map(drop)
    }

    async fn restore(&self, environment: &str, point: &str) -> laravel::Result<()> {
        self.run("restore", &[environment, point]).await.map(drop)
    }

    async fn forget(&self, environment: &str, point: &str) -> laravel::Result<()> {
        self.run("forget", &[environment, point]).await.map(drop)
    }

    async fn destroy(&self, environment: &str) -> laravel::Result<()> {
        self.run("destroy", &[environment]).await.map(drop)
    }

    async fn prune(&self) -> laravel::Result<Vec<String>> {
        let output = self.run("prune", &[]).await?;

        Ok(output
            .lines()
            .map(str::to_owned)
            .filter(|line| !line.is_empty())
            .collect())
    }
}

fn is_time_of_day(text: &str) -> bool {
    let Some((hour, minute)) = text.split_once(':') else {
        return false;
    };

    hour.len() == 2
        && minute.len() == 2
        && hour.parse::<u8>().is_ok_and(|hour| hour < 24)
        && minute.parse::<u8>().is_ok_and(|minute| minute < 60)
}

fn is_database_name(name: &str) -> bool {
    (1..=63).contains(&name.len())
        && name
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || character == '_')
}

fn default_timezone() -> String {
    "UTC".into()
}

fn default_cleaning_helper() -> String {
    "/usr/local/sbin/preview-environments-cleaning".into()
}

fn default_helper() -> String {
    "/usr/local/sbin/preview-environments-zfs".into()
}
