use std::path::Path;
use std::process::Output;
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use tokio::process::Command;
use tokio_util::sync::CancellationToken;

const GIT_TIMEOUT: Duration = Duration::from_secs(10 * 60);

pub struct Git<'a> {
    pub authorization: Option<&'a str>,
    pub cancel: &'a CancellationToken,
}

impl Git<'_> {
    pub async fn run(&self, cwd: &Path, args: &[&str]) -> Result<String> {
        stdout(&self.output(cwd, args).await?)
    }

    pub async fn output(&self, cwd: &Path, args: &[&str]) -> Result<Output> {
        let mut command = Command::new("git");
        if let Some(authorization) = self.authorization {
            command.args([
                "-c",
                &format!("http.extraHeader=Authorization: {authorization}"),
            ]);
        }
        command
            .args(args)
            .current_dir(cwd)
            .env("GIT_TERMINAL_PROMPT", "0")
            .kill_on_drop(true);
        tokio::select! {
            () = self.cancel.cancelled() => bail!("git was cancelled"),
            result = tokio::time::timeout(GIT_TIMEOUT, command.output()) => {
                result.map_err(|_| anyhow!("git timed out"))?.context("failed to run git")
            }
        }
    }
}

pub fn stdout(output: &Output) -> Result<String> {
    if !output.status.success() {
        bail!(
            "git failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}
