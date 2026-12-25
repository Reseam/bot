use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use serde::Deserialize;
use tracing::error;

use super::source::{self, Repo};
use crate::{App, settings};

const POLL_INTERVAL: Duration = Duration::from_secs(60 * 60);
const STABLE_RELEASES: usize = 2;

#[derive(Deserialize)]
struct Index {
    releases: Vec<Release>,
}

#[derive(Deserialize)]
struct Release {
    version: String,
    prerelease: bool,
    #[serde(default)]
    description: String,
}

impl Release {
    fn summary(&self) -> String {
        let kind = if self.prerelease {
            "pre-release"
        } else {
            "stable"
        };
        format!("{} ({kind})\n{}", self.version, self.description.trim())
    }
}

pub fn spawn(app: Arc<App>) {
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(POLL_INTERVAL);
        loop {
            interval.tick().await;
            if let Err(error) = refresh(&app).await {
                error!(error = %format!("{error:#}"), "failed to refresh releases");
            }
        }
    });
}

async fn refresh(app: &App) -> Result<()> {
    let (manager, patches) =
        tokio::try_join!(update(app, Repo::Manager), update(app, Repo::Patches))?;
    let latest = format!("# Reseam Manager\n{manager}\n\n# reseam-patches\n{patches}");
    settings::set_latest_releases(&app.db, app.config.discord.guild_id, &latest).await
}

async fn update(app: &App, repo: Repo) -> Result<String> {
    let url = format!("https://api.reseam.app/{}.json", repo.name());
    let releases = app
        .http
        .get(&url)
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .with_context(|| format!("failed to fetch {url}"))?
        .json::<Index>()
        .await
        .with_context(|| format!("failed to read {url}"))?
        .releases;
    let newest_stable = releases
        .iter()
        .position(|release| !release.prerelease)
        .with_context(|| format!("{url} lists no stable release"))?;
    source::update(&app.config.data_dir, repo, &releases[newest_stable].version).await?;
    Ok(releases
        .iter()
        .enumerate()
        .filter(|(index, release)| *index < newest_stable || !release.prerelease)
        .take(newest_stable + STABLE_RELEASES)
        .map(|(_, release)| release.summary())
        .collect::<Vec<_>>()
        .join("\n\n"))
}
