use laravel::process::Process;
use laravel::time::{Span, ToSpan};

use crate::config::preview::Server;
use crate::support::cleaning::{self, Column, ForeignKey};
use crate::support::database::{Engine, Refresh, Zfs};

const PIPE: &str = r#"eval "$1" | "${@:2}""#;

pub struct Refresher {
    zfs: Zfs,
    refresh: Refresh,
}

#[derive(Debug, thiserror::Error)]
#[error("couldn't {action}: {output}")]
pub struct CommandFailed {
    action: &'static str,
    output: String,
}

impl Refresher {
    pub fn for_server(server: &Server) -> Result<Self, String> {
        if server.database.driver != "zfs" {
            return Err("only servers with the zfs database driver have a golden copy to refresh".into());
        }

        let zfs = Zfs::from_server(server)?;
        let refresh = zfs
            .refresh()
            .cloned()
            .ok_or_else(|| format!("[servers.{}.database.refresh] isn't set up", server.name))?;

        Ok(Self { zfs, refresh })
    }

    pub fn settings(&self) -> &Refresh {
        &self.refresh
    }

    pub fn cleans(&self) -> bool {
        !self.refresh.already_clean
    }

    pub fn engine(&self) -> Engine {
        self.zfs.engine()
    }

    fn cleaning_socket(&self) -> &str {
        self.refresh
            .cleaning_socket
            .as_deref()
            .unwrap_or_else(|| self.engine().cleaning_socket())
    }

    pub async fn check_room(&self) -> laravel::Result<()> {
        let command = [
            "sudo",
            "-n",
            &self.refresh.cleaning_helper,
            "check",
            self.engine().name(),
        ];

        run("check the cleaning room", self.on_cleaner(&command), 1.minutes())
            .await
            .map(drop)
    }

    pub async fn open_room(&self) -> laravel::Result<()> {
        let command = [
            "sudo",
            "-n",
            &self.refresh.cleaning_helper,
            "open",
            self.engine().name(),
            self.zfs.database(),
        ];

        run("open the cleaning room", self.on_cleaner(&command), 10.minutes())
            .await
            .map(drop)
    }

    pub async fn close_room(&self) -> laravel::Result<()> {
        let command = ["sudo", "-n", &self.refresh.cleaning_helper, "close"];

        run("close the cleaning room", self.on_cleaner(&command), 10.minutes())
            .await
            .map(drop)
    }

    pub async fn load_backup_into_room(&self) -> laravel::Result<()> {
        let command = pipe_into(&self.refresh.backup, self.room_client());

        run("load the backup", self.on_cleaner(&command), 3.hours())
            .await
            .map(drop)
    }

    pub async fn columns(&self) -> laravel::Result<Vec<Column>> {
        let output = self
            .ask("read the backup's tables", cleaning::columns_query(self.engine()))
            .await?;

        Ok(cleaning::parse_columns_output(&output))
    }

    pub async fn triggers(&self) -> laravel::Result<Vec<(String, String)>> {
        let output = self
            .ask("read the backup's triggers", cleaning::triggers_query(self.engine()))
            .await?;

        Ok(cleaning::parse_triggers_output(&output))
    }

    pub async fn foreign_keys(&self) -> laravel::Result<Vec<ForeignKey>> {
        let Some(query) = cleaning::foreign_keys_query(self.engine()) else {
            return Ok(Vec::new());
        };
        let output = self.ask("read the backup's links between tables", query).await?;

        Ok(cleaning::parse_foreign_keys_output(&output))
    }

    async fn ask(&self, action: &'static str, query: &str) -> laravel::Result<String> {
        let command = self.engine().query(self.cleaning_socket(), self.zfs.database(), query);

        run(action, self.on_cleaner(&command), 5.minutes()).await
    }

    pub async fn clean(&self, statements: &str) -> laravel::Result<()> {
        run(
            "clean the backup",
            self.on_cleaner(&self.room_client()).input(statements.to_owned()),
            3.hours(),
        )
        .await
        .map(drop)
    }

    pub async fn open_golden(&self) -> laravel::Result<()> {
        self.zfs.open_golden().await
    }

    pub async fn copy_into_golden(&self) -> laravel::Result<()> {
        let dump = shell_words(&self.engine().dump(self.cleaning_socket(), self.zfs.database()));
        let source = match &self.refresh.clean_on {
            Some(host) => shell_words(&ssh(host, &dump)),
            None => dump,
        };
        let command = pipe_into(&source, self.golden_client());

        run(
            "copy the cleaned data into the golden copy",
            Process::new(command),
            3.hours(),
        )
        .await
        .map(drop)
    }

    pub async fn load_backup_into_golden(&self) -> laravel::Result<()> {
        let command = pipe_into(&self.refresh.backup, self.golden_client());

        run("load the backup into the golden copy", Process::new(command), 3.hours())
            .await
            .map(drop)
    }

    pub async fn save_golden(&self) -> laravel::Result<String> {
        self.zfs.save_golden().await
    }

    pub async fn abort_golden(&self) -> laravel::Result<()> {
        self.zfs.abort_golden().await
    }

    fn room_client(&self) -> Vec<String> {
        self.engine().client(self.cleaning_socket(), self.zfs.database())
    }

    fn golden_client(&self) -> Vec<String> {
        self.engine().client(&self.zfs.golden_socket(), self.zfs.database())
    }

    fn on_cleaner<S: AsRef<str>>(&self, command: &[S]) -> Process {
        match &self.refresh.clean_on {
            Some(host) => Process::new(ssh(host, &shell_words(command))),
            None => Process::new(command.iter().map(|word| word.as_ref().to_owned()).collect::<Vec<_>>()),
        }
    }
}

async fn run(action: &'static str, process: Process, timeout: Span) -> laravel::Result<String> {
    let result = process.timeout(timeout).run().await?;

    if result.failed() {
        let output = format!("{}\n{}", result.error_output(), result.output());
        let lines: Vec<&str> = output.lines().map(str::trim).filter(|line| !line.is_empty()).collect();

        return Err(CommandFailed {
            action,
            output: lines[lines.len().saturating_sub(5)..].join("\n"),
        }
        .into());
    }

    Ok(result.output().into_owned())
}

fn pipe_into(source: &str, client: Vec<String>) -> Vec<String> {
    let mut command = ["bash", "-o", "pipefail", "-c", PIPE, "bash", source]
        .map(str::to_owned)
        .to_vec();
    command.extend(client);

    command
}

fn ssh(host: &str, command: &str) -> Vec<String> {
    [
        "ssh",
        "-o",
        "BatchMode=yes",
        "-o",
        "ConnectTimeout=30",
        "--",
        host,
        command,
    ]
    .map(str::to_owned)
    .to_vec()
}

pub fn shell_words<S: AsRef<str>>(words: &[S]) -> String {
    words
        .iter()
        .map(|word| shell_quote(word.as_ref()))
        .collect::<Vec<_>>()
        .join(" ")
}

fn shell_quote(word: &str) -> String {
    let is_plain = !word.is_empty()
        && word
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || "-_./=:@,+".contains(character));

    if is_plain {
        word.to_owned()
    } else {
        format!("'{}'", word.replace('\'', r"'\''"))
    }
}
