use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use laravel::config::{Config, Env, Section};
use serde::Deserialize;
use toml::{Table, Value};

use crate::support::cleaning::{self, Cleaning};
use crate::support::refresh::Refresher;
use crate::support::{database, hosting, placeholders, source_control};

#[derive(Clone, Section)]
pub struct Access {
    /// The GitHub usernames allowed to sign in, separated by commas.
    #[env("ALLOWED_GITHUB_USERS", separator = ",")]
    pub allowed_github_users: Vec<String>,
}

impl Access {
    pub fn allows(&self, login: &str) -> bool {
        self.allowed_github_users
            .iter()
            .any(|allowed| allowed.trim().eq_ignore_ascii_case(login))
    }
}

#[derive(Clone, Debug)]
pub struct Preview {
    pub default_server: String,
    pub branch: String,
    pub servers: Vec<Server>,
    pub source_control: Vec<SourceControl>,
    pub sites: Vec<Site>,
    pub cleaning: Cleaning,
}

#[derive(Clone, Debug)]
pub struct Server {
    pub name: String,
    pub provider: String,
    pub domain: String,
    pub user: String,
    pub max_environments: u32,
    pub lets_encrypt: bool,
    pub redis: Option<Redis>,
    pub database: Database,
    pub templates: BTreeMap<String, String>,
    pub options: Table,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Redis {
    pub first: u32,
    pub last: u32,
    pub variables: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct Database {
    pub driver: String,
    pub engine: String,
    pub options: Table,
}

#[derive(Clone, Debug)]
pub struct SourceControl {
    pub name: String,
    pub provider: String,
    pub options: Table,
}

#[derive(Clone, Debug)]
pub struct Site {
    pub key: String,
    pub repository: String,
    pub source_control: String,
    pub from: String,
    pub subdomain: String,
    pub database: bool,
    pub redis: bool,
    pub isolated_user: Option<String>,
    pub lets_encrypt: Option<bool>,
    pub horizon: Option<bool>,
    pub scheduler: Option<bool>,
    pub env: Vec<(String, String)>,
}

#[derive(Clone)]
pub struct PreviewSettings(Result<Arc<Preview>, Arc<Vec<String>>>);

#[derive(Debug, thiserror::Error)]
#[error("the preview environments config has problems:\n  - {}", .0.join("\n  - "))]
pub struct SetupProblems(pub Arc<Vec<String>>);

impl Preview {
    pub fn server(&self, name: &str) -> Option<&Server> {
        self.servers.iter().find(|server| server.name == name)
    }

    pub fn site(&self, key: &str) -> Option<&Site> {
        self.sites.iter().find(|site| site.key == key)
    }

    pub fn source_control(&self, name: &str) -> Option<&SourceControl> {
        self.source_control.iter().find(|account| account.name == name)
    }
}

pub fn preview() -> Result<Arc<Preview>, SetupProblems> {
    match &laravel::config().section::<PreviewSettings>().0 {
        Ok(preview) => Ok(preview.clone()),
        Err(problems) => Err(SetupProblems(problems.clone())),
    }
}

pub fn load(config: &mut Config, env: &Env) {
    let path: String = env
        .get("PREVIEW_CONFIG")
        .unwrap_or_else(|| "preview-environments.toml".to_owned());
    let path = config.app.base_path.join(path);

    config.set(PreviewSettings(read(&path, env).map(Arc::new).map_err(Arc::new)));
}

fn read(path: &Path, env: &Env) -> Result<Preview, Vec<String>> {
    let text = std::fs::read_to_string(path).map_err(|error| {
        vec![format!(
            "couldn't read {} ({error}); copy preview-environments.example.toml there to start",
            path.display()
        )]
    })?;

    let mut document: Table =
        toml::from_str(&text).map_err(|error| vec![format!("{} isn't valid TOML: {error}", path.display())])?;

    let mut problems = Vec::new();
    resolve_secrets(&mut document, "", env, &mut problems);

    let preview = parse(document, &mut problems);

    match preview {
        Some(preview) if problems.is_empty() => Ok(preview),
        _ => Err(problems),
    }
}

fn resolve_secrets(table: &mut Table, path: &str, env: &Env, problems: &mut Vec<String>) {
    for (key, value) in table.iter_mut() {
        let path = join(path, key);

        match value {
            Value::String(text) => *text = resolve_secret(text, &path, env, problems),
            Value::Table(table) => resolve_secrets(table, &path, env, problems),
            _ => {}
        }
    }
}

fn resolve_secret(text: &str, path: &str, env: &Env, problems: &mut Vec<String>) -> String {
    let mut resolved = String::new();
    let mut rest = text;

    while let Some(start) = rest.find("${") {
        let Some(length) = rest[start..].find('}') else {
            break;
        };
        let name = &rest[start + 2..start + length];

        resolved.push_str(&rest[..start]);

        match env.get::<String>(name) {
            Some(value) => resolved.push_str(&value),
            None => problems.push(format!("`{path}` uses ${{{name}}}, which isn't set in .env")),
        }

        rest = &rest[start + length + 1..];
    }

    resolved.push_str(rest);
    resolved
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawPreview {
    default_server: Option<String>,
    #[serde(default = "default_branch")]
    branch: String,
    #[serde(default)]
    servers: Table,
    #[serde(default)]
    source_control: Table,
    #[serde(default)]
    sites: Table,
    cleaning: Option<Value>,
}

#[derive(Deserialize)]
struct RawServer {
    provider: String,
    domain: String,
    #[serde(default = "default_user")]
    user: String,
    #[serde(default = "default_max_environments")]
    max_environments: u32,
    #[serde(default = "yes")]
    lets_encrypt: bool,
    redis: Option<Redis>,
    database: RawDatabase,
    #[serde(default)]
    templates: Table,
    #[serde(flatten)]
    options: Table,
}

#[derive(Deserialize)]
struct RawDatabase {
    driver: String,
    #[serde(default = "default_engine")]
    engine: String,
    #[serde(flatten)]
    options: Table,
}

#[derive(Deserialize)]
struct RawSourceControl {
    provider: String,
    #[serde(flatten)]
    options: Table,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawSite {
    repository: String,
    source_control: Option<String>,
    #[serde(default = "default_from")]
    from: String,
    subdomain: String,
    #[serde(default)]
    database: bool,
    #[serde(default)]
    redis: bool,
    isolated_user: Option<String>,
    lets_encrypt: Option<bool>,
    horizon: Option<bool>,
    scheduler: Option<bool>,
    #[serde(default)]
    env: Table,
}

fn parse(document: Table, problems: &mut Vec<String>) -> Option<Preview> {
    let raw: RawPreview = deserialize(Value::Table(document), "the config", problems)?;

    let cleaning = cleaning::parse(raw.cleaning, problems);
    let source_control = parse_source_control(raw.source_control, problems);
    let sites = parse_sites(raw.sites, &source_control, problems);
    let servers = parse_servers(raw.servers, &sites, problems);

    if !raw.branch.contains("{name}") {
        problems.push(format!("`branch` is `{}`, but it needs {{name}} in it", raw.branch));
    }

    for server in &servers {
        if let Ok(refresher) = Refresher::for_server(server)
            && refresher.cleans()
            && cleaning.is_empty()
        {
            problems.push(format!(
                "`servers.{}.database.refresh` cleans each backup, but there's no [cleaning.tables] saying how. \
                 Add it, or set already_clean = true if the backups are cleaned somewhere else",
                server.name
            ));
        }
    }

    let default_server = match raw.default_server {
        Some(name) => {
            if !servers.iter().any(|server| server.name == name) {
                problems.push(format!("`default_server` is `{name}`, but there's no [servers.{name}]"));
            }

            name
        }
        None => servers.first().map(|server| server.name.clone()).unwrap_or_default(),
    };

    Some(Preview {
        default_server,
        branch: raw.branch,
        servers,
        source_control,
        sites,
        cleaning,
    })
}

fn parse_source_control(accounts: Table, problems: &mut Vec<String>) -> Vec<SourceControl> {
    if accounts.is_empty() {
        problems.push("add a [source_control.<name>] section, such as [source_control.github]".into());
    }

    accounts
        .into_iter()
        .filter_map(|(name, value)| {
            let path = format!("source_control.{name}");
            let raw: RawSourceControl = deserialize(value, &path, problems)?;
            let account = SourceControl {
                name,
                provider: raw.provider,
                options: raw.options,
            };

            if let Err(problem) = source_control::validate(&account) {
                problems.push(format!("`{path}`: {problem}"));
            }

            Some(account)
        })
        .collect()
}

fn parse_sites(sites: Table, accounts: &[SourceControl], problems: &mut Vec<String>) -> Vec<Site> {
    if sites.is_empty() {
        problems.push("add at least one [sites.<key>] section".into());
    }

    let keys: Vec<String> = sites.keys().cloned().collect();

    sites
        .into_iter()
        .filter_map(|(key, value)| {
            let path = format!("sites.{key}");
            let raw: RawSite = deserialize(value, &path, problems)?;

            if !is_site_key(&key) {
                problems.push(format!(
                    "`{path}`: site keys use lowercase letters, numbers and underscores, starting with a letter"
                ));
            }

            if !raw.subdomain.contains("{name}") {
                problems.push(format!("`{path}.subdomain` needs {{name}} in it"));
            }

            let source_control = match raw.source_control {
                Some(name) => name,
                None => accounts.first().map(|account| account.name.clone()).unwrap_or_default(),
            };

            if !accounts.iter().any(|account| account.name == source_control) {
                problems.push(format!(
                    "`{path}.source_control` is `{source_control}`, but there's no [source_control.{source_control}]"
                ));
            }

            let env = raw
                .env
                .into_iter()
                .filter_map(|(name, value)| {
                    let text = match value {
                        Value::String(text) => text,
                        Value::Integer(number) => number.to_string(),
                        Value::Boolean(flag) => flag.to_string(),
                        Value::Float(number) => number.to_string(),
                        _ => {
                            problems.push(format!("`{path}.env.{name}` must be text, a number or true/false"));

                            return None;
                        }
                    };

                    Some((name, text))
                })
                .collect::<Vec<_>>();

            let patterns = [("subdomain", &raw.subdomain)]
                .into_iter()
                .map(|(field, pattern)| (format!("{path}.{field}"), pattern.clone()))
                .chain(
                    raw.isolated_user
                        .iter()
                        .map(|pattern| (format!("{path}.isolated_user"), pattern.clone())),
                )
                .chain(
                    env.iter()
                        .map(|(name, value)| (format!("{path}.env.{name}"), value.clone())),
                );

            for (field, pattern) in patterns {
                for unknown in placeholders::unknown(&pattern, &keys) {
                    problems.push(format!("`{field}` uses {{{unknown}}}, which isn't a known placeholder"));
                }
            }

            Some(Site {
                key,
                repository: raw.repository,
                source_control,
                from: raw.from,
                subdomain: raw.subdomain,
                database: raw.database,
                redis: raw.redis,
                isolated_user: raw.isolated_user,
                lets_encrypt: raw.lets_encrypt,
                horizon: raw.horizon,
                scheduler: raw.scheduler,
                env,
            })
        })
        .collect()
}

fn parse_servers(servers: Table, sites: &[Site], problems: &mut Vec<String>) -> Vec<Server> {
    if servers.is_empty() {
        problems.push("add at least one [servers.<name>] section".into());
    }

    servers
        .into_iter()
        .filter_map(|(name, value)| {
            let path = format!("servers.{name}");
            let raw: RawServer = deserialize(value, &path, problems)?;

            let templates: BTreeMap<String, String> = raw
                .templates
                .into_iter()
                .filter_map(|(key, value)| match value {
                    Value::Integer(id) => Some((key, id.to_string())),
                    Value::String(id) => Some((key, id)),
                    _ => {
                        problems.push(format!("`{path}.templates.{key}` must be a site ID"));

                        None
                    }
                })
                .collect();

            for site in sites {
                if !templates.contains_key(&site.key) {
                    problems.push(format!(
                        "`{path}.templates` has no template site for `{}`",
                        site.key
                    ));
                }
            }

            for key in templates.keys() {
                if !sites.iter().any(|site| &site.key == key) {
                    problems.push(format!("`{path}.templates.{key}` doesn't match any [sites.{key}]"));
                }
            }

            if let Some(redis) = &raw.redis {
                let available = (redis.last + 1).saturating_sub(redis.first);

                if redis.variables.is_empty() || available < redis.variables.len() as u32 {
                    problems.push(format!(
                        "`{path}.redis` needs at least one variable, and room between `first` and `last` for all of them"
                    ));
                }
            } else if sites.iter().any(|site| site.redis) {
                problems.push(format!("`{path}` needs a `redis` setting, because some sites use Redis"));
            }

            if raw.max_environments == 0 {
                problems.push(format!("`{path}.max_environments` must be at least 1"));
            }

            let server = Server {
                name,
                provider: raw.provider,
                domain: raw.domain.trim_matches('.').to_owned(),
                user: raw.user,
                max_environments: raw.max_environments,
                lets_encrypt: raw.lets_encrypt,
                redis: raw.redis,
                database: Database {
                    driver: raw.database.driver,
                    engine: raw.database.engine,
                    options: raw.database.options,
                },
                templates,
                options: raw.options,
            };

            if let Err(problem) = hosting::validate(&server) {
                problems.push(format!("`{path}`: {problem}"));
            }

            if let Err(problem) = database::validate(&server) {
                problems.push(format!("`{path}.database`: {problem}"));
            }

            Some(server)
        })
        .collect()
}

fn deserialize<T: for<'de> Deserialize<'de>>(value: Value, path: &str, problems: &mut Vec<String>) -> Option<T> {
    value
        .try_into()
        .map_err(|error: toml::de::Error| problems.push(format!("`{path}`: {}", error.message())))
        .ok()
}

fn is_site_key(key: &str) -> bool {
    key.starts_with(|first: char| first.is_ascii_lowercase())
        && key
            .chars()
            .all(|character| character.is_ascii_lowercase() || character.is_ascii_digit() || character == '_')
}

fn join(path: &str, key: &str) -> String {
    if path.is_empty() {
        key.to_owned()
    } else {
        format!("{path}.{key}")
    }
}

fn default_branch() -> String {
    "preview/{name}".into()
}

fn default_user() -> String {
    "forge".into()
}

fn default_max_environments() -> u32 {
    4
}

fn default_engine() -> String {
    "mariadb".into()
}

fn default_from() -> String {
    "main".into()
}

fn yes() -> bool {
    true
}
