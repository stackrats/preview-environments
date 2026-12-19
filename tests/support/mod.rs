#![allow(dead_code)]

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

use app::actions::environments::plan_sites;
use app::config::preview;
use app::models::{Environment, EnvironmentStatus, User};
use laravel::http::Method;
use laravel::http::client::{self, FakeResponse, HttpFake, Request};
use laravel::model::create;
use serde_json::{Value, json};

pub const API_TEMPLATE_ENV: &str = "APP_NAME=Acme
APP_ENV=production
APP_KEY=base64:dGVtcGxhdGUta2V5LXRlbXBsYXRlLWtleS10ZW1wbGF0ZQ==
APP_URL=https://api.example.dev
FRONTEND_URL=https://suite.example.dev
SESSION_DOMAIN=.example.dev
SANCTUM_STATEFUL_DOMAINS=suite.example.dev,api.example.dev
DB_CONNECTION=mariadb
DB_HOST=127.0.0.1
DB_DATABASE=forge
DB_USERNAME=forge
DB_PASSWORD=secret
REDIS_DB=0
REDIS_CACHE_DB=1
";

pub const SUITE_TEMPLATE_ENV: &str = "VITE_APP_NAME=Suite
VITE_API_URL=https://api.example.dev
";

pub const API_DEPLOY_SCRIPT: &str = "cd /home/forge/api.example.dev
git pull origin $FORGE_SITE_BRANCH
php artisan migrate --force
";

pub const ZFS_HELPER: &str = "sudo -n /usr/local/sbin/preview-environments-zfs *";

pub const CLEANING_HELPER: &str = "sudo -n /usr/local/sbin/preview-environments-cleaning *";

pub async fn planned_environment(name: &str, status: EnvironmentStatus) -> Environment {
    let preview = preview::preview().expect("the test settings load");
    let server = preview.server("lab").expect("the lab server exists");
    let sites = plan_sites(&preview, server, name, &BTreeMap::new());
    let existing = Environment::query().count().await.expect("environments can be counted") as u32;

    create!(Environment::factory() {
        name: name,
        active_name: name,
        status: status,
        sites: sites,
        redis_first: Some(2 + existing * 2),
    })
    .await
    .expect("the environment is saved")
}

pub async fn person() -> User {
    create!(User::factory() { login: "octocat" })
        .await
        .expect("the person is saved")
}

#[derive(Clone, Debug)]
pub struct FakeSite {
    pub id: String,
    pub name: String,
    pub user: String,
    pub status: String,
    pub site_type: String,
    pub php_version: String,
    pub root_directory: String,
    pub web_directory: String,
    pub zero_downtime: bool,
    polls_until_installed: u32,
}

#[derive(Clone, Debug, Default)]
pub struct FakeRecipe {
    pub name: String,
    pub user: String,
    pub script: String,
    pub servers: Vec<Value>,
}

#[derive(Default)]
struct State {
    sites: BTreeMap<String, FakeSite>,
    integrations: BTreeMap<String, (bool, bool)>,
    recipes: BTreeMap<String, FakeRecipe>,
    removed_recipes: Vec<FakeRecipe>,
    recipe_output: String,
    refuses_recipes: bool,
    events: Vec<String>,
    envs: BTreeMap<String, String>,
    scripts: BTreeMap<String, String>,
    branches: BTreeSet<String>,
    ahead: BTreeMap<String, u64>,
    certificates: Vec<String>,
    deploys: Vec<String>,
    deploy_status: String,
    install_polls: u32,
    next_id: u64,
}

#[derive(Clone)]
pub struct FakeLab {
    state: Arc<Mutex<State>>,
}

pub fn fake_lab() -> (HttpFake, FakeLab) {
    let lab = FakeLab {
        state: Arc::new(Mutex::new(State {
            deploy_status: "finished".into(),
            recipe_output: "Running...\npreview-environments: removed\n".into(),
            next_id: 200,
            ..State::default()
        })),
    };

    lab.add_site("11", "api.example.dev", "forge", "deployed", "laravel");
    lab.add_site("12", "suite.example.dev", "forge", "deployed", "other");

    {
        let mut state = lab.state.lock().unwrap();
        let suite = state.sites.get_mut("12").unwrap();
        suite.php_version = "php84".into();
        suite.web_directory = "/dist".into();
        suite.zero_downtime = false;
        state.integrations.insert("11".into(), (true, true));
        state.envs.insert("11".into(), API_TEMPLATE_ENV.into());
        state.envs.insert("12".into(), SUITE_TEMPLATE_ENV.into());
        state.scripts.insert("11".into(), API_DEPLOY_SCRIPT.into());
        state
            .scripts
            .insert("12".into(), "cd /home/forge/suite.example.dev\nnpm run build\n".into());
    }

    let responder = lab.clone();
    let http = client::fake()
        .with("*", move |request: &Request| responder.respond(request))
        .prevent_stray_requests();

    (http, lab)
}

impl FakeLab {
    pub fn add_site(&self, id: &str, name: &str, user: &str, status: &str, site_type: &str) {
        self.state.lock().unwrap().sites.insert(
            id.into(),
            FakeSite {
                id: id.into(),
                name: name.into(),
                user: user.into(),
                status: status.into(),
                site_type: site_type.into(),
                php_version: "php85".into(),
                root_directory: "/".into(),
                web_directory: "/public".into(),
                zero_downtime: true,
                polls_until_installed: 0,
            },
        );
    }

    pub fn site_named(&self, name: &str) -> Option<FakeSite> {
        self.state
            .lock()
            .unwrap()
            .sites
            .values()
            .find(|site| site.name == name)
            .cloned()
    }

    pub fn env_of(&self, name: &str) -> String {
        let site = self.site_named(name).expect("the site exists");

        self.state
            .lock()
            .unwrap()
            .envs
            .get(&site.id)
            .cloned()
            .unwrap_or_default()
    }

    pub fn script_of(&self, name: &str) -> String {
        let site = self.site_named(name).expect("the site exists");

        self.state
            .lock()
            .unwrap()
            .scripts
            .get(&site.id)
            .cloned()
            .unwrap_or_default()
    }

    pub fn add_branch(&self, repository: &str, branch: &str) {
        self.state
            .lock()
            .unwrap()
            .branches
            .insert(format!("{repository}:{branch}"));
    }

    pub fn has_branch(&self, repository: &str, branch: &str) -> bool {
        self.state
            .lock()
            .unwrap()
            .branches
            .contains(&format!("{repository}:{branch}"))
    }

    pub fn set_ahead(&self, repository: &str, branch: &str, commits: u64) {
        self.state
            .lock()
            .unwrap()
            .ahead
            .insert(format!("{repository}:{branch}"), commits);
    }

    pub fn integrations_of(&self, name: &str) -> (bool, bool) {
        let site = self.site_named(name).expect("the site exists");

        self.state
            .lock()
            .unwrap()
            .integrations
            .get(&site.id)
            .copied()
            .unwrap_or_default()
    }

    pub fn set_integrations(&self, name: &str, horizon: bool, scheduler: bool) {
        let site = self.site_named(name).expect("the site exists");

        self.state
            .lock()
            .unwrap()
            .integrations
            .insert(site.id, (horizon, scheduler));
    }

    pub fn events(&self) -> Vec<String> {
        self.state.lock().unwrap().events.clone()
    }

    pub fn recipe_output(&self, output: &str) {
        self.state.lock().unwrap().recipe_output = output.into();
    }

    pub fn refuse_recipes(&self) {
        self.state.lock().unwrap().refuses_recipes = true;
    }

    pub fn recipes(&self) -> Vec<FakeRecipe> {
        self.state.lock().unwrap().recipes.values().cloned().collect()
    }

    pub fn removed_recipes(&self) -> Vec<FakeRecipe> {
        self.state.lock().unwrap().removed_recipes.clone()
    }

    pub fn slow_installs(&self, polls: u32) {
        self.state.lock().unwrap().install_polls = polls;
    }

    pub fn fail_deploys(&self) {
        self.state.lock().unwrap().deploy_status = "failed".into();
    }

    pub fn certificates(&self) -> Vec<String> {
        self.state.lock().unwrap().certificates.clone()
    }

    pub fn deploys(&self) -> Vec<String> {
        self.state.lock().unwrap().deploys.clone()
    }

    fn respond(&self, request: &Request) -> FakeResponse {
        let url = request.url();

        if let Some(rest) = url.strip_prefix("https://forge.laravel.com/api/orgs/acme") {
            return self.forge(request.method(), rest, request);
        }

        if let Some(rest) = url.strip_prefix("https://api.github.com/repos/") {
            return self.github(request.method(), rest, request);
        }

        client::response()
            .status(599)
            .body(format!("unexpected request to {url}"))
    }

    fn forge(&self, method: &Method, rest: &str, request: &Request) -> FakeResponse {
        let (path, query) = rest.split_once('?').unwrap_or((rest, ""));
        let segments: Vec<&str> = path.trim_matches('/').split('/').collect();
        let mut state = self.state.lock().unwrap();

        match (method.as_str(), segments.as_slice()) {
            ("GET", ["servers", "100"]) => ok(json!({ "data": { "id": "100", "attributes": { "name": "lab" } } })),
            ("GET", ["sites", id]) => match state.sites.get_mut(*id) {
                Some(site) => {
                    if site.status == "installing" {
                        match site.polls_until_installed {
                            0 => site.status = "installed".into(),
                            _ => site.polls_until_installed -= 1,
                        }
                    }

                    ok(json!({ "data": site_json(site) }))
                }
                None => client::response().status(404).json(json!({ "message": "Not found." })),
            },
            ("GET", ["servers", "100", "sites"]) => {
                let wanted = query_value(query, "filter[name]");
                let found: Vec<Value> = state
                    .sites
                    .values()
                    .filter(|site| wanted.as_deref().is_none_or(|name| site.name == name))
                    .map(site_json)
                    .collect();

                ok(json!({ "data": found }))
            }
            ("POST", ["servers", "100", "sites"]) => {
                let body = request.data();
                if body["allow_wildcard_subdomains"].is_null() {
                    return missing_field("allow_wildcard_subdomains", "allow wildcard subdomains");
                }
                let site_type = body["type"].as_str().unwrap_or_default();
                if !SITE_TYPES.contains(&site_type) {
                    return invalid_field("type", "type");
                }
                let php_version = body["php_version"].as_str().unwrap_or("php85");
                if !PHP_VERSIONS.contains(&php_version) {
                    return invalid_field("php_version", "php version");
                }
                state.next_id += 1;
                let id = state.next_id.to_string();
                let site = FakeSite {
                    id: id.clone(),
                    name: body["name"].as_str().unwrap_or_default().to_owned(),
                    user: body["isolated_user"].as_str().unwrap_or("forge").to_owned(),
                    status: "installing".into(),
                    site_type: site_type.to_owned(),
                    php_version: php_version.to_owned(),
                    root_directory: body["root_directory"].as_str().unwrap_or("/").to_owned(),
                    web_directory: body["web_directory"].as_str().unwrap_or("/public").to_owned(),
                    zero_downtime: body["zero_downtime_deployments"].as_bool().unwrap_or(false),
                    polls_until_installed: state.install_polls,
                };
                let response = json!({ "data": site_json(&site) });

                state.sites.insert(id, site);

                client::response().status(202).json(response)
            }
            ("DELETE", ["servers", "100", "sites", id]) => {
                let name = state.sites.get(*id).map(|site| site.name.clone()).unwrap_or_default();
                state.events.push(format!("delete site {name}"));
                state.sites.remove(*id);

                client::response().status(202)
            }
            ("GET", ["servers", "100", "sites", id, "environment"]) => ok(json!({
                "data": { "id": id, "attributes": { "content": state.envs.get(*id).cloned().unwrap_or_default() } }
            })),
            ("PUT", ["servers", "100", "sites", id, "environment"]) => {
                let content = request.data()["environment"].as_str().unwrap_or_default().to_owned();
                state.envs.insert((*id).to_owned(), content);

                client::response().status(202)
            }
            ("GET", ["servers", "100", "sites", id, "deployments", "script"]) => ok(json!({
                "data": { "id": id, "attributes": { "content": state.scripts.get(*id).cloned().unwrap_or_default() } }
            })),
            ("PUT", ["servers", "100", "sites", id, "deployments", "script"]) => {
                let content = request.data()["content"].as_str().unwrap_or_default().to_owned();
                state.scripts.insert((*id).to_owned(), content);

                ok(json!({ "data": { "id": id, "attributes": {} } }))
            }
            ("GET", ["servers", "100", "sites", id, "domains"]) => {
                let name = state.sites.get(*id).map(|site| site.name.clone()).unwrap_or_default();

                ok(json!({ "data": [{ "id": format!("d{id}"), "attributes": { "name": name } }] }))
            }
            ("POST", ["servers", "100", "sites", id, "domains", _, "certificates"]) => {
                if request.data()["letsencrypt"]["key_type"].is_null() {
                    return missing_field("letsencrypt.key_type", "letsencrypt.key type");
                }
                let name = state.sites.get(*id).map(|site| site.name.clone()).unwrap_or_default();
                state.certificates.push(name);

                client::response()
                    .status(202)
                    .json(json!({ "data": { "id": "1", "attributes": {} } }))
            }
            ("POST", ["servers", "100", "sites", id, "deployments"]) => {
                let name = state.sites.get(*id).map(|site| site.name.clone()).unwrap_or_default();
                state.deploys.push(name);

                client::response().status(202).json(json!({
                    "data": { "id": format!("deploy-{id}"), "attributes": { "status": "queued" } }
                }))
            }
            ("GET", ["servers", "100", "sites", _, "deployments", deployment]) => ok(json!({
                "data": { "id": deployment, "attributes": { "status": state.deploy_status } }
            })),
            ("GET", ["servers", "100", "sites", id, "integrations", integration]) => {
                if !state.sites.contains_key(*id) {
                    return client::response().status(404).json(json!({ "message": "Not found." }));
                }

                let (horizon, scheduler) = state.integrations.get(*id).copied().unwrap_or_default();

                match *integration {
                    "horizon" => ok(json!({ "data": {
                        "id": "1",
                        "type": "horizonIntegrations",
                        "attributes": { "enabled": horizon.to_string(), "horizon_installed": true },
                    } })),
                    _ => ok(json!({ "data": {
                        "id": "1",
                        "type": "laravelSchedulerIntegrations",
                        "attributes": { "enabled": scheduler, "laravel_installed": true },
                    } })),
                }
            }
            (verb @ ("POST" | "DELETE"), ["servers", "100", "sites", id, "integrations", integration]) => {
                let name = state.sites.get(*id).map(|site| site.name.clone()).unwrap_or_default();
                let enabled = verb == "POST";
                let entry = state.integrations.entry((*id).to_owned()).or_default();

                match *integration {
                    "horizon" => entry.0 = enabled,
                    _ => entry.1 = enabled,
                }

                state.events.push(format!(
                    "{} {integration} on {name}",
                    if enabled { "start" } else { "stop" }
                ));

                client::response().status(202)
            }
            ("POST", ["recipes"]) if state.refuses_recipes => client::response()
                .status(403)
                .json(json!({ "message": "This action is unauthorized." })),
            ("POST", ["recipes"]) => {
                let body = request.data();
                state.next_id += 1;
                let id = format!("r{}", state.next_id);
                let recipe = FakeRecipe {
                    name: body["name"].as_str().unwrap_or_default().to_owned(),
                    user: body["user"].as_str().unwrap_or_default().to_owned(),
                    script: body["script"].as_str().unwrap_or_default().to_owned(),
                    servers: Vec::new(),
                };

                state.recipes.insert(id.clone(), recipe);

                ok(json!({ "data": { "id": id, "type": "recipes", "attributes": { "name": body["name"] } } }))
            }
            ("POST", ["recipes", id, "runs"]) => {
                let servers = request.data()["servers"].as_array().cloned().unwrap_or_default();

                match state.recipes.get_mut(*id) {
                    Some(recipe) => {
                        recipe.servers = servers;

                        client::response().status(202)
                    }
                    None => client::response().status(404).json(json!({ "message": "Not found." })),
                }
            }
            ("GET", ["recipes", id, "runs"]) => {
                let runs = match state.recipes.get(*id) {
                    Some(recipe) if !recipe.servers.is_empty() => vec![json!({
                        "id": "1",
                        "type": "recipeLogs",
                        "attributes": { "status": "finished", "output": state.recipe_output },
                    })],
                    _ => Vec::new(),
                };

                ok(json!({ "data": runs }))
            }
            ("DELETE", ["recipes", id]) => {
                if let Some(recipe) = state.recipes.remove(*id) {
                    state.removed_recipes.push(recipe);
                }

                client::response().status(204)
            }
            _ => client::response()
                .status(599)
                .body(format!("unexpected Forge request {method} {rest}")),
        }
    }

    fn github(&self, method: &Method, rest: &str, request: &Request) -> FakeResponse {
        let mut state = self.state.lock().unwrap();
        let mut parts = rest.splitn(3, '/');
        let owner = parts.next().unwrap_or_default();
        let name = parts.next().unwrap_or_default();
        let repository = format!("{owner}/{name}");
        let tail = parts.next().unwrap_or_default();

        match (method.as_str(), tail) {
            ("GET", "") => ok(json!({ "full_name": repository })),
            ("GET", tail) if tail.starts_with("git/ref/heads/") => {
                let branch = &tail["git/ref/heads/".len()..];

                if branch == "main" || state.branches.contains(&format!("{repository}:{branch}")) {
                    ok(json!({ "object": { "sha": "abc123" } }))
                } else {
                    client::response().status(404).json(json!({ "message": "Not Found" }))
                }
            }
            ("POST", "git/refs") => {
                let reference = request.data()["ref"].as_str().unwrap_or_default().to_owned();
                let branch = reference.trim_start_matches("refs/heads/");
                state.branches.insert(format!("{repository}:{branch}"));

                client::response().status(201).json(json!({ "ref": reference }))
            }
            ("GET", tail) if tail.starts_with("compare/") => {
                let range = &tail["compare/".len()..];
                let branch = range.split_once("...").map(|(_, branch)| branch).unwrap_or_default();
                let key = format!("{repository}:{branch}");

                if state.branches.contains(&key) {
                    ok(json!({ "ahead_by": state.ahead.get(&key).copied().unwrap_or(0) }))
                } else {
                    client::response().status(404).json(json!({ "message": "Not Found" }))
                }
            }
            ("DELETE", tail) if tail.starts_with("git/refs/heads/") => {
                let branch = &tail["git/refs/heads/".len()..];
                state.branches.remove(&format!("{repository}:{branch}"));

                client::response().status(204)
            }
            _ => client::response()
                .status(599)
                .body(format!("unexpected GitHub request {method} {rest}")),
        }
    }
}

fn ok(body: Value) -> FakeResponse {
    client::response().json(body)
}

fn missing_field(field: &str, label: &str) -> FakeResponse {
    let message = format!("The {label} field is required.");

    client::response()
        .status(422)
        .json(json!({ "message": message, "errors": { field: [message] } }))
}

fn invalid_field(field: &str, label: &str) -> FakeResponse {
    let message = format!("The selected {label} is invalid.");

    client::response()
        .status(422)
        .json(json!({ "message": message, "errors": { field: [message] } }))
}

const SITE_TYPES: [&str; 11] = [
    "laravel",
    "symfony",
    "statamic",
    "wordpress",
    "phpmyadmin",
    "php",
    "nextjs",
    "nuxtjs",
    "static-html",
    "other",
    "custom",
];

const PHP_VERSIONS: [&str; 7] = ["php80", "php81", "php82", "php83", "php84", "php85", "php86"];

fn site_json(site: &FakeSite) -> Value {
    let release = if site.zero_downtime { "/current" } else { "" };
    let root = match site.root_directory.as_str() {
        "/" => String::new(),
        folder => folder.to_owned(),
    };
    let root_directory = format!("/home/{}/{}{release}{root}", site.user, site.name);
    let (major, minor) = site.php_version.trim_start_matches("php").split_at(1);

    json!({
        "id": site.id,
        "type": "sites",
        "attributes": {
            "name": site.name,
            "status": site.status,
            "user": site.user,
            "app_type": shown_app_type(&site.site_type),
            "php_version": format!("PHP {major}.{minor}"),
            "root_directory": root_directory,
            "web_directory": format!("{root_directory}{}", site.web_directory),
            "zero_downtime_deployments": site.zero_downtime,
        }
    })
}

fn shown_app_type(site_type: &str) -> &'static str {
    match site_type {
        "laravel" => "Laravel",
        "php" => "PHP",
        "static-html" => "Static HTML",
        "nextjs" => "Next.js",
        _ => "Custom",
    }
}

fn query_value(query: &str, key: &str) -> Option<String> {
    query.split('&').find_map(|pair| {
        let (name, value) = pair.split_once('=')?;

        (decode(name) == key).then(|| decode(value))
    })
}

fn decode(text: &str) -> String {
    let mut decoded = Vec::new();
    let bytes = text.as_bytes();
    let mut index = 0;

    while index < bytes.len() {
        match bytes[index] {
            b'%' if index + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[index + 1..index + 3]).unwrap_or("00");
                decoded.push(u8::from_str_radix(hex, 16).unwrap_or(b'?'));
                index += 3;
            }
            b'+' => {
                decoded.push(b' ');
                index += 1;
            }
            byte => {
                decoded.push(byte);
                index += 1;
            }
        }
    }

    String::from_utf8_lossy(&decoded).into_owned()
}
