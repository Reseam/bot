use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Output;
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use schemars::JsonSchema;
use serde::Deserialize;
use tokio_util::sync::CancellationToken;

use crate::git::{Git, stdout};
use crate::text::truncate_chars;

const FORGE: &str = "https://git.reseam.app/reseam";
const RELEASE_REF: &str = "refs/source/release";
const TIMEOUT: Duration = Duration::from_secs(20);
const TRANSLATIONS: &str = ":(exclude,glob)**/values-*/**";
const NO_MATCHES: i32 = 1;
const MAX_MATCHES: usize = 80;
const MAX_LINES: usize = 300;
const LINE_CHARS: usize = 300;

#[derive(Clone, Copy, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Repo {
    Manager,
    Patches,
}

impl Repo {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Manager => "manager",
            Self::Patches => "patches",
        }
    }

    fn path(self, data_dir: &Path) -> PathBuf {
        data_dir.join("source").join(self.name())
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Scope {
    /// English names and descriptions people see in the apps, settings and Reseam Manager
    Names,
    /// Everything except translations
    Code,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Search {
    repo: Repo,
    pattern: String,
    /// Directory or file to search, such as apps/youtube (default: everything)
    path: Option<String>,
    scope: Scope,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Read {
    repo: Repo,
    path: String,
    /// First line to read (default: 1)
    start: Option<usize>,
}

pub async fn update(data_dir: &Path, repo: Repo, version: &str) -> Result<()> {
    fetch(
        &repo.path(data_dir),
        &format!("{FORGE}/{}.git", repo.name()),
        version,
    )
    .await
    .with_context(|| format!("failed to update the {} source", repo.name()))
}

async fn fetch(root: &Path, url: &str, version: &str) -> Result<()> {
    tokio::fs::create_dir_all(root)
        .await
        .context("failed to create the source directory")?;
    let git = Git {
        authorization: None,
        cancel: &CancellationToken::new(),
    };
    git.run(root, &["init", "--quiet", "--bare", "."]).await?;
    let release = format!("+refs/tags/v{version}:{RELEASE_REF}");
    git.run(
        root,
        &["fetch", "--quiet", "--no-tags", "--depth=1", url, &release],
    )
    .await?;
    Ok(())
}

pub async fn search(
    data_dir: &Path,
    cancel: &CancellationToken,
    search: &Search,
) -> Result<String> {
    let path = search.path.as_deref().unwrap_or(".").trim_end_matches('/');
    let included = match search.scope {
        Scope::Names => format!(":(glob){path}/**/values/strings.xml"),
        Scope::Code => format!(":(glob){path}"),
    };
    let args = [
        "grep",
        "--line-number",
        "--ignore-case",
        "--perl-regexp",
        "-I",
        "-e",
        &search.pattern,
        RELEASE_REF,
        "--",
        &included,
        TRANSLATIONS,
    ];
    let output = git(&search.repo.path(data_dir), cancel, &args).await?;
    if output.status.code() == Some(NO_MATCHES) {
        return Ok("No matches.".to_owned());
    }
    let output = stdout(&output)?;
    let prefix = format!("{RELEASE_REF}:");
    let total = output.lines().count();
    let mut text = output
        .lines()
        .take(MAX_MATCHES)
        .map(|line| truncate_chars(line.strip_prefix(&prefix).unwrap_or(line), LINE_CHARS))
        .collect::<Vec<_>>()
        .join("\n");
    if total > MAX_MATCHES {
        write!(
            text,
            "\n{total} matches, showing {MAX_MATCHES}. Narrow the pattern or path."
        )?;
    }
    Ok(text)
}

pub async fn read(data_dir: &Path, cancel: &CancellationToken, read: &Read) -> Result<String> {
    let start = read.start.unwrap_or(1).max(1);
    let object = format!("{RELEASE_REF}:{}", read.path);
    let output = stdout(&git(&read.repo.path(data_dir), cancel, &["show", &object]).await?)?;
    let total = output.lines().count();
    let text = output
        .lines()
        .enumerate()
        .skip(start - 1)
        .take(MAX_LINES)
        .map(|(index, line)| format!("{}: {}", index + 1, truncate_chars(line, LINE_CHARS)))
        .collect::<Vec<_>>()
        .join("\n");
    if text.is_empty() {
        bail!("{} has {total} lines", read.path);
    }
    Ok(format!("{text}\n({total} lines in total)"))
}

async fn git(root: &Path, cancel: &CancellationToken, args: &[&str]) -> Result<Output> {
    let git = Git {
        authorization: None,
        cancel,
    };
    tokio::time::timeout(TIMEOUT, git.output(root, args))
        .await
        .map_err(|_| anyhow!("this took too long; narrow the pattern or path"))?
}

#[cfg(test)]
mod tests;
