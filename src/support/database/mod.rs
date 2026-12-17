use async_trait::async_trait;
use laravel::db;
use serde::{Deserialize, Serialize};

use crate::config::preview::Server;
use crate::support::hosting;

mod empty;
mod engine;
mod zfs;

pub use empty::Empty;
pub use engine::Engine;
pub use zfs::{Refresh, Zfs};

#[async_trait]
pub trait DatabaseDriver: Send + Sync {
    fn supports_save_points(&self) -> bool;

    async fn check(&self) -> laravel::Result<String>;

    async fn create(&self, environment: &str, users: &[String]) -> laravel::Result<Connection>;

    async fn is_ready(&self, environment: &str) -> laravel::Result<bool>;

    async fn reset(&self, environment: &str, users: &[String]) -> laravel::Result<()>;

    async fn save(&self, environment: &str, point: &str) -> laravel::Result<()>;

    async fn restore(&self, environment: &str, point: &str) -> laravel::Result<()>;

    async fn forget(&self, environment: &str, point: &str) -> laravel::Result<()>;

    async fn destroy(&self, environment: &str) -> laravel::Result<()>;

    async fn prune(&self) -> laravel::Result<Vec<String>>;
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, db::Json)]
pub struct Connection {
    pub host: String,
    pub port: Option<u16>,
    pub socket: Option<String>,
    pub database: String,
    pub username: Option<String>,
    pub password: String,
    #[serde(default)]
    pub sqlite: bool,
}

impl Connection {
    pub fn variables(&self, site_user: &str) -> Vec<(String, String)> {
        if self.sqlite {
            return vec![("DB_DATABASE".to_owned(), self.database.clone())];
        }

        let mut variables = vec![
            ("DB_HOST".to_owned(), self.host.clone()),
            ("DB_PORT".to_owned(), self.port.unwrap_or(3306).to_string()),
            ("DB_DATABASE".to_owned(), self.database.clone()),
            (
                "DB_USERNAME".to_owned(),
                self.username.clone().unwrap_or_else(|| site_user.to_owned()),
            ),
            ("DB_PASSWORD".to_owned(), self.password.clone()),
        ];

        if let Some(socket) = &self.socket {
            variables.push(("DB_SOCKET".to_owned(), socket.clone()));
        }

        variables
    }
}

#[derive(Debug, thiserror::Error)]
#[error("this server's database can't {0}")]
pub struct Unsupported(pub &'static str);

pub fn validate(server: &Server) -> Result<(), String> {
    Engine::parse(&server.database.engine)?;

    match server.database.driver.as_str() {
        "zfs" => Zfs::from_server(server).map(drop),
        "empty" => Empty::settings(server).map(drop),
        other => Err(format!(
            "`{other}` isn't a database driver this app knows; use `zfs` or `empty`"
        )),
    }
}

pub fn for_server(server: &Server) -> laravel::Result<Box<dyn DatabaseDriver>> {
    match server.database.driver.as_str() {
        "zfs" => Ok(Box::new(Zfs::from_server(server).map_err(laravel::Error::msg)?)),
        "empty" => Ok(Box::new(Empty::new(server, hosting::for_server(server)?)?)),
        other => Err(laravel::Error::msg(format!("unknown database driver `{other}`"))),
    }
}
