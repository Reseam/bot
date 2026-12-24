use anyhow::{Context, Result};
use poise::serenity_prelude as serenity;
use sqlx::SqlitePool;

use crate::App;
use crate::db::{discord_id, stored_discord_id};
use crate::text::{DISCORD_MESSAGE_LIMIT, truncate_chars};

const FAILURES_TO_ALERT: usize = 3;
const FAILURE_WINDOW_SECS: i64 = 24 * 60 * 60;

pub async fn post(app: &App, discord: &serenity::Context, text: &str) -> Result<()> {
    app.config
        .support()?
        .alerts_channel_id
        .send_message(
            discord,
            serenity::CreateMessage::new()
                .content(truncate_chars(text, DISCORD_MESSAGE_LIMIT))
                .allowed_mentions(serenity::CreateAllowedMentions::new()),
        )
        .await
        .context("failed to post an alert")?;
    Ok(())
}

pub async fn record_failure(
    db: &SqlitePool,
    rule: &str,
    user_id: serenity::UserId,
    thread_id: serenity::ChannelId,
) -> Result<Option<Vec<serenity::ChannelId>>> {
    let now = serenity::Timestamp::now().unix_timestamp();
    sqlx::query("DELETE FROM support_failures WHERE created_at < ?")
        .bind(now - FAILURE_WINDOW_SECS)
        .execute(db)
        .await
        .context("failed to forget old failed fixes")?;
    let added = sqlx::query(
        "INSERT OR IGNORE INTO support_failures (rule, user_id, thread_id, created_at) \
         VALUES (?, ?, ?, ?)",
    )
    .bind(rule)
    .bind(discord_id(user_id.get())?)
    .bind(discord_id(thread_id.get())?)
    .bind(now)
    .execute(db)
    .await
    .context("failed to save failed fix")?
    .rows_affected();
    let threads = sqlx::query_scalar::<_, i64>(
        "SELECT thread_id FROM support_failures WHERE rule = ? ORDER BY created_at",
    )
    .bind(rule)
    .fetch_all(db)
    .await
    .context("failed to read failed fixes")?
    .into_iter()
    .map(|id| stored_discord_id(id).map(serenity::ChannelId::new))
    .collect::<Result<Vec<_>>>()?;
    Ok((added == 1 && threads.len() == FAILURES_TO_ALERT).then_some(threads))
}

#[cfg(test)]
mod tests;
