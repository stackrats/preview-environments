use super::Connection;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Engine {
    MariaDb,
    MySql,
    PostgreSql,
    Sqlite,
}

impl Engine {
    pub fn parse(name: &str) -> Result<Self, String> {
        match name {
            "mariadb" => Ok(Self::MariaDb),
            "mysql" => Ok(Self::MySql),
            "postgresql" => Ok(Self::PostgreSql),
            "sqlite" => Ok(Self::Sqlite),
            other => Err(format!(
                "`{other}` isn't a database engine this app knows; use `mariadb`, `mysql`, `postgresql` or `sqlite`"
            )),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::MariaDb => "mariadb",
            Self::MySql => "mysql",
            Self::PostgreSql => "postgresql",
            Self::Sqlite => "sqlite",
        }
    }

    pub fn port(self) -> Option<u16> {
        match self {
            Self::MariaDb | Self::MySql => Some(3306),
            Self::PostgreSql => Some(5432),
            Self::Sqlite => None,
        }
    }

    pub fn socket(self) -> &'static str {
        match self {
            Self::MariaDb | Self::MySql => "/run/preview-environments/{name}/mysqld.sock",
            Self::PostgreSql => "/run/preview-environments/{name}",
            Self::Sqlite => "/var/lib/preview-environments/{name}",
        }
    }

    pub fn cleaning_socket(self) -> &'static str {
        match self {
            Self::MariaDb | Self::MySql => "/run/preview-environments-cleaning/mysqld.sock",
            Self::PostgreSql => "/run/preview-environments-cleaning",
            Self::Sqlite => "/var/lib/preview-environments-cleaning",
        }
    }

    pub fn connection(self, socket: String, database: &str) -> Connection {
        match self {
            Self::MariaDb | Self::MySql => Connection {
                host: "localhost".into(),
                port: None,
                socket: Some(socket),
                database: database.to_owned(),
                username: None,
                password: String::new(),
                sqlite: false,
            },
            Self::PostgreSql => Connection {
                host: socket,
                port: self.port(),
                socket: None,
                database: database.to_owned(),
                username: None,
                password: String::new(),
                sqlite: false,
            },
            Self::Sqlite => Connection {
                host: String::new(),
                port: None,
                socket: None,
                database: sqlite_file(&socket, database),
                username: None,
                password: String::new(),
                sqlite: true,
            },
        }
    }

    pub fn client(self, socket: &str, database: &str) -> Vec<String> {
        match self {
            Self::MariaDb => words(&[
                "mariadb",
                "--no-defaults",
                &format!("--socket={socket}"),
                "--max-allowed-packet=1G",
                database,
            ]),
            Self::MySql => words(&[
                "mysql",
                "--no-defaults",
                &format!("--socket={socket}"),
                "--max-allowed-packet=1G",
                database,
            ]),
            Self::PostgreSql => words(&[
                "psql",
                "--no-psqlrc",
                "--quiet",
                "--set=ON_ERROR_STOP=1",
                &format!("--host={socket}"),
                "--port=5432",
                &format!("--dbname={database}"),
                "--output=/dev/null",
            ]),
            Self::Sqlite => words(&["sqlite3", "-bail", &sqlite_file(socket, database)]),
        }
    }

    pub fn query(self, socket: &str, database: &str, query: &str) -> Vec<String> {
        match self {
            Self::MariaDb => words(&[
                "mariadb",
                "--no-defaults",
                &format!("--socket={socket}"),
                "--batch",
                "--skip-column-names",
                "--execute",
                query,
                database,
            ]),
            Self::MySql => words(&[
                "mysql",
                "--no-defaults",
                &format!("--socket={socket}"),
                "--batch",
                "--skip-column-names",
                "--execute",
                query,
                database,
            ]),
            Self::PostgreSql => words(&[
                "psql",
                "--no-psqlrc",
                "--quiet",
                "--set=ON_ERROR_STOP=1",
                &format!("--host={socket}"),
                "--port=5432",
                "--no-align",
                "--tuples-only",
                "--field-separator=\t",
                &format!("--dbname={database}"),
                &format!("--command={query}"),
            ]),
            Self::Sqlite => words(&[
                "sqlite3",
                "-batch",
                "-bail",
                "-noheader",
                "-list",
                "-separator",
                "\t",
                &sqlite_file(socket, database),
                query,
            ]),
        }
    }

    pub fn dump(self, socket: &str, database: &str) -> Vec<String> {
        match self {
            Self::MariaDb => words(&[
                "mariadb-dump",
                "--no-defaults",
                "--single-transaction",
                "--routines",
                "--hex-blob",
                &format!("--socket={socket}"),
                database,
            ]),
            Self::MySql => words(&[
                "mysqldump",
                "--no-defaults",
                "--single-transaction",
                "--routines",
                "--hex-blob",
                "--set-gtid-purged=OFF",
                "--no-tablespaces",
                &format!("--socket={socket}"),
                database,
            ]),
            Self::PostgreSql => words(&[
                "pg_dump",
                "--no-owner",
                "--no-privileges",
                "--no-blobs",
                &format!("--host={socket}"),
                "--port=5432",
                &format!("--dbname={database}"),
            ]),
            Self::Sqlite => words(&["sqlite3", "-bail", &sqlite_file(socket, database), ".dump"]),
        }
    }
}

fn sqlite_file(folder: &str, database: &str) -> String {
    format!("{folder}/{database}.sqlite")
}

fn words(words: &[&str]) -> Vec<String> {
    words.iter().map(|word| (*word).to_owned()).collect()
}
