use async_trait::async_trait;
use laravel::http::client::{self, PendingRequest};
use serde::Deserialize;
use serde_json::json;

use super::{SourceControl, is_safe_ref};
use crate::config::preview::SourceControl as Account;
use crate::support::responses::checked;

pub struct GitHub {
    token: String,
    api_url: String,
    web_url: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GitHubSettings {
    token: String,
    #[serde(default = "default_api_url")]
    api_url: String,
    #[serde(default = "default_web_url")]
    web_url: String,
}

#[derive(Deserialize)]
struct Reference {
    object: Object,
}

#[derive(Deserialize)]
struct Object {
    sha: String,
}

#[derive(Deserialize)]
struct Comparison {
    ahead_by: u64,
}

impl GitHub {
    pub fn from_account(account: &Account) -> Result<Self, String> {
        let settings: GitHubSettings = toml::Value::Table(account.options.clone())
            .try_into()
            .map_err(|error: toml::de::Error| error.message().to_owned())?;

        if settings.token.trim().is_empty() {
            return Err("`token` is empty".into());
        }

        Ok(Self {
            token: settings.token,
            api_url: settings.api_url.trim_end_matches('/').to_owned(),
            web_url: settings.web_url.trim_end_matches('/').to_owned(),
        })
    }

    fn api(&self) -> PendingRequest {
        client::base_url(&self.api_url)
            .token(&self.token)
            .accept("application/vnd.github+json")
            .header("x-github-api-version", "2022-11-28")
            .header("user-agent", "preview-environments")
    }

    async fn branch_sha(&self, repository: &str, branch: &str) -> laravel::Result<Option<String>> {
        let (owner, name) = split(repository)?;
        let branch = safe(branch)?;

        let response = self
            .api()
            .get("/repos/{owner}/{name}/git/ref/heads/{+branch}")
            .url_parameters([("owner", owner), ("name", name), ("branch", branch)])
            .await?;

        if response.status() == 404 {
            return Ok(None);
        }

        Ok(Some(checked("GitHub", response)?.json::<Reference>()?.object.sha))
    }
}

#[async_trait]
impl SourceControl for GitHub {
    fn provider(&self) -> &str {
        "github"
    }

    fn branch_url(&self, repository: &str, branch: &str) -> String {
        format!("{}/{repository}/tree/{branch}", self.web_url)
    }

    async fn check(&self, repository: &str) -> laravel::Result<()> {
        let (owner, name) = split(repository)?;

        let response = self
            .api()
            .get("/repos/{owner}/{name}")
            .url_parameters([("owner", owner), ("name", name)])
            .await?;

        checked("GitHub", response)?;

        Ok(())
    }

    async fn create_branch(&self, repository: &str, branch: &str, from: &str) -> laravel::Result<()> {
        if self.branch_sha(repository, branch).await?.is_some() {
            return Ok(());
        }

        let Some(sha) = self.branch_sha(repository, from).await? else {
            return Err(laravel::workflow::fatal(MissingBranch {
                repository: repository.to_owned(),
                branch: from.to_owned(),
            }));
        };
        let (owner, name) = split(repository)?;

        let response = self
            .api()
            .post("/repos/{owner}/{name}/git/refs")
            .url_parameters([("owner", owner), ("name", name)])
            .json(json!({ "ref": format!("refs/heads/{}", safe(branch)?), "sha": sha }))
            .await?;

        if response.status() == 422 && self.branch_sha(repository, branch).await?.is_some() {
            return Ok(());
        }

        checked("GitHub", response)?;

        Ok(())
    }

    async fn unmerged_commits(&self, repository: &str, branch: &str, base: &str) -> laravel::Result<Option<u64>> {
        let (owner, name) = split(repository)?;
        let range = format!("{}...{}", safe(base)?, safe(branch)?);

        let response = self
            .api()
            .get("/repos/{owner}/{name}/compare/{+range}")
            .url_parameters([("owner", owner), ("name", name), ("range", range.as_str())])
            .await?;

        if response.status() == 404 {
            return Ok(None);
        }

        Ok(Some(checked("GitHub", response)?.json::<Comparison>()?.ahead_by))
    }

    async fn delete_branch(&self, repository: &str, branch: &str) -> laravel::Result<()> {
        let (owner, name) = split(repository)?;
        let branch = safe(branch)?;

        let response = self
            .api()
            .delete("/repos/{owner}/{name}/git/refs/heads/{+branch}")
            .url_parameters([("owner", owner), ("name", name), ("branch", branch)])
            .await?;

        if matches!(response.status().as_u16(), 404 | 422) {
            return Ok(());
        }

        checked("GitHub", response)?;

        Ok(())
    }
}

#[derive(Debug, thiserror::Error)]
#[error("the branch `{branch}` doesn't exist in {repository}")]
struct MissingBranch {
    repository: String,
    branch: String,
}

#[derive(Debug, thiserror::Error)]
#[error("`{0}` isn't a valid repository or branch name")]
struct InvalidName(String);

fn split(repository: &str) -> laravel::Result<(&str, &str)> {
    repository
        .split_once('/')
        .filter(|(owner, name)| is_safe_ref(owner) && is_safe_ref(name) && !name.contains('/'))
        .ok_or_else(|| laravel::workflow::fatal(InvalidName(repository.to_owned())))
}

fn safe(name: &str) -> laravel::Result<&str> {
    if is_safe_ref(name) {
        Ok(name)
    } else {
        Err(laravel::workflow::fatal(InvalidName(name.to_owned())))
    }
}

fn default_api_url() -> String {
    "https://api.github.com".into()
}

fn default_web_url() -> String {
    "https://github.com".into()
}
