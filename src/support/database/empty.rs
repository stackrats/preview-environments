use async_trait::async_trait;
use serde::Deserialize;

use super::{Connection, DatabaseDriver, Engine, Unsupported};
use crate::config::preview::Server;
use crate::support::hosting::{DatabaseStatus, Hosting, NewDatabase};

pub struct Empty {
    hosting: Box<dyn Hosting>,
    host: String,
    port: Option<u16>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EmptySettings {
    #[serde(default = "default_host")]
    host: String,
    port: Option<u16>,
}

impl Empty {
    pub fn settings(server: &Server) -> Result<EmptySettings, String> {
        if Engine::parse(&server.database.engine)? == Engine::Sqlite {
            return Err(
                "the `empty` driver makes each database on the server's database server, and SQLite has none; \
                 use the `zfs` driver"
                    .into(),
            );
        }

        toml::Value::Table(server.database.options.clone())
            .try_into()
            .map_err(|error: toml::de::Error| error.message().to_owned())
    }

    pub fn new(server: &Server, hosting: Box<dyn Hosting>) -> laravel::Result<Self> {
        let settings = Self::settings(server).map_err(laravel::Error::msg)?;
        let engine = Engine::parse(&server.database.engine).map_err(laravel::Error::msg)?;

        Ok(Self {
            hosting,
            host: settings.host,
            port: settings.port.or(engine.port()),
        })
    }

    async fn create_database(&self, environment: &str) -> laravel::Result<String> {
        let password = laravel::str::random(32);

        self.hosting
            .create_database(&NewDatabase {
                name: database_name(environment),
                user: database_name(environment),
                password: password.clone(),
            })
            .await?;

        Ok(password)
    }
}

#[async_trait]
impl DatabaseDriver for Empty {
    fn supports_save_points(&self) -> bool {
        false
    }

    async fn check(&self) -> laravel::Result<String> {
        self.hosting.check().await?;

        Ok("Each environment gets an empty database; its own deploy fills it.".into())
    }

    async fn create(&self, environment: &str, _users: &[String]) -> laravel::Result<Connection> {
        let password = self.create_database(environment).await?;

        Ok(Connection {
            host: self.host.clone(),
            port: self.port,
            socket: None,
            database: database_name(environment),
            username: Some(database_name(environment)),
            password,
            sqlite: false,
        })
    }

    async fn is_ready(&self, environment: &str) -> laravel::Result<bool> {
        Ok(self.hosting.database_status(&database_name(environment)).await? == DatabaseStatus::Ready)
    }

    async fn reset(&self, _environment: &str, _users: &[String]) -> laravel::Result<()> {
        Err(Unsupported("be reset").into())
    }

    async fn save(&self, _environment: &str, _point: &str) -> laravel::Result<()> {
        Err(Unsupported("keep save points").into())
    }

    async fn restore(&self, _environment: &str, _point: &str) -> laravel::Result<()> {
        Err(Unsupported("keep save points").into())
    }

    async fn forget(&self, _environment: &str, _point: &str) -> laravel::Result<()> {
        Ok(())
    }

    async fn destroy(&self, environment: &str) -> laravel::Result<()> {
        self.hosting.delete_database(&database_name(environment)).await
    }

    async fn prune(&self) -> laravel::Result<Vec<String>> {
        Ok(Vec::new())
    }
}

pub fn database_name(environment: &str) -> String {
    format!("preview_{}", environment.replace('-', "_"))
}

fn default_host() -> String {
    "127.0.0.1".into()
}
