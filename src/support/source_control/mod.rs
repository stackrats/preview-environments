use async_trait::async_trait;

use crate::config::preview::SourceControl as Account;

mod github;

pub use github::GitHub;

#[async_trait]
pub trait SourceControl: Send + Sync {
    fn provider(&self) -> &str;

    fn branch_url(&self, repository: &str, branch: &str) -> String;

    async fn check(&self, repository: &str) -> laravel::Result<()>;

    async fn create_branch(&self, repository: &str, branch: &str, from: &str) -> laravel::Result<()>;

    async fn unmerged_commits(&self, repository: &str, branch: &str, base: &str) -> laravel::Result<Option<u64>>;

    async fn delete_branch(&self, repository: &str, branch: &str) -> laravel::Result<()>;
}

pub fn validate(account: &Account) -> Result<(), String> {
    match account.provider.as_str() {
        "github" => GitHub::from_account(account).map(drop),
        other => Err(format!(
            "`{other}` isn't a source control provider this app supports yet; use `github`"
        )),
    }
}

pub fn for_account(account: &Account) -> laravel::Result<Box<dyn SourceControl>> {
    match account.provider.as_str() {
        "github" => Ok(Box::new(GitHub::from_account(account).map_err(laravel::Error::msg)?)),
        other => Err(laravel::Error::msg(format!(
            "unknown source control provider `{other}`"
        ))),
    }
}

pub fn is_safe_ref(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with(['/', '.', '-'])
        && !name.ends_with(['/', '.'])
        && !name.contains("..")
        && !name.contains("//")
        && name
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || matches!(character, '/' | '-' | '_' | '.'))
}
