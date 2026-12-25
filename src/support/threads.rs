use anyhow::{Context, Result};
use poise::serenity_prelude as serenity;
use sqlx::{FromRow, SqlitePool};

use crate::db::{discord_id, stored_discord_id};

const QUIET_SECS: i64 = 24 * 60 * 60;

#[derive(Clone, Copy, Debug, Eq, PartialEq, sqlx::Type)]
#[sqlx(rename_all = "lowercase")]
pub enum State {
    Active,
    Team,
    Closed,
}

pub struct Thread {
    pub id: serenity::ChannelId,
    pub user_id: serenity::UserId,
    pub conversation_id: i64,
    pub state: State,
}

#[derive(FromRow)]
struct ThreadRow {
    thread_id: i64,
    user_id: i64,
    conversation_id: i64,
    state: State,
}

impl TryFrom<ThreadRow> for Thread {
    type Error = anyhow::Error;

    fn try_from(row: ThreadRow) -> Result<Self> {
        Ok(Self {
            id: serenity::ChannelId::new(stored_discord_id(row.thread_id)?),
            user_id: serenity::UserId::new(stored_discord_id(row.user_id)?),
            conversation_id: row.conversation_id,
            state: row.state,
        })
    }
}

pub async fn create(
    db: &SqlitePool,
    id: serenity::ChannelId,
    user_id: serenity::UserId,
    conversation_id: i64,
) -> Result<Thread> {
    let thread = Thread {
        id,
        user_id,
        conversation_id,
        state: State::Active,
    };
    sqlx::query(
        "INSERT INTO support_threads (thread_id, user_id, conversation_id, state, updated_at) \
         VALUES (?, ?, ?, ?, ?)",
    )
    .bind(discord_id(id.get())?)
    .bind(discord_id(user_id.get())?)
    .bind(conversation_id)
    .bind(thread.state)
    .bind(serenity::Timestamp::now().unix_timestamp())
    .execute(db)
    .await
    .context("failed to save help thread")?;
    Ok(thread)
}

pub async fn get(db: &SqlitePool, id: serenity::ChannelId) -> Result<Option<Thread>> {
    sqlx::query_as::<_, ThreadRow>("SELECT thread_id, user_id, conversation_id, state FROM support_threads WHERE thread_id = ?")
        .bind(discord_id(id.get())?)
        .fetch_optional(db)
        .await
        .context("failed to read help thread")?
        .map(Thread::try_from)
        .transpose()
}

pub async fn recent_for(db: &SqlitePool, user_id: serenity::UserId) -> Result<Option<Thread>> {
    sqlx::query_as::<_, ThreadRow>(
        "SELECT thread_id, user_id, conversation_id, state FROM support_threads \
         WHERE user_id = ? AND state != ? AND updated_at > ? \
         ORDER BY updated_at DESC LIMIT 1",
    )
    .bind(discord_id(user_id.get())?)
    .bind(State::Closed)
    .bind(serenity::Timestamp::now().unix_timestamp() - QUIET_SECS)
    .fetch_optional(db)
    .await
    .context("failed to find a recent help thread")?
    .map(Thread::try_from)
    .transpose()
}

pub async fn set_state(db: &SqlitePool, id: serenity::ChannelId, state: State) -> Result<()> {
    sqlx::query("UPDATE support_threads SET state = ?, updated_at = ? WHERE thread_id = ?")
        .bind(state)
        .bind(serenity::Timestamp::now().unix_timestamp())
        .bind(discord_id(id.get())?)
        .execute(db)
        .await
        .context("failed to update help thread")?;
    Ok(())
}

pub async fn touch(db: &SqlitePool, id: serenity::ChannelId) -> Result<()> {
    sqlx::query("UPDATE support_threads SET updated_at = ? WHERE thread_id = ?")
        .bind(serenity::Timestamp::now().unix_timestamp())
        .bind(discord_id(id.get())?)
        .execute(db)
        .await
        .context("failed to touch help thread")?;
    Ok(())
}
