use std::sync::Arc;

use anyhow::Result;
use poise::serenity_prelude as serenity;

use crate::{App, access, chat};

mod alerts;
mod history;
pub mod playbook;
mod prompt;
pub mod releases;
mod runs;
mod source;
mod threads;
mod tools;

use threads::State;

pub async fn handle_message(
    app: &Arc<App>,
    discord: &serenity::Context,
    message: &serenity::Message,
) -> Result<bool> {
    let (Some(config), Some(guild_id)) = (&app.config.support, message.guild_id) else {
        return Ok(false);
    };
    if message.author.bot || message.webhook_id.is_some() || !is_user_message(message) {
        return Ok(false);
    }
    let staff = access::is_staff(
        &app.config,
        message.author.id,
        access::author_roles(message),
    );
    if message.channel_id == config.help_channel_id {
        if staff || replies_to_someone_else(message) {
            return Ok(false);
        }
        handle_help_request(app, discord, guild_id, message).await?;
        return Ok(true);
    }
    let Some(thread) = threads::get(&app.db, message.channel_id).await? else {
        return Ok(false);
    };
    if staff {
        if calls_bot(discord, message, guild_id) {
            runs::answer(app, discord, guild_id, &thread, message).await?;
        } else {
            threads::set_state(&app.db, thread.id, State::Team).await?;
            if let Some(run) = app.runs.get_conversation(thread.conversation_id) {
                run.cancel.cancel();
            }
        }
    } else if message.author.id == thread.user_id {
        if thread.state == State::Team && !calls_bot(discord, message, guild_id) {
            threads::touch(&app.db, thread.id).await?;
        } else {
            runs::answer(app, discord, guild_id, &thread, message).await?;
        }
    }
    Ok(true)
}

pub async fn handle_thread_update(app: &App, thread: &serenity::GuildChannel) -> Result<()> {
    if thread
        .thread_metadata
        .is_some_and(|metadata| metadata.archived)
    {
        threads::set_state(&app.db, thread.id, State::Closed).await?;
    }
    Ok(())
}

async fn handle_help_request(
    app: &Arc<App>,
    discord: &serenity::Context,
    guild_id: serenity::GuildId,
    message: &serenity::Message,
) -> Result<()> {
    let _lock = app.help_locks.lock(&message.author.id).await;
    let recent = threads::recent_for(&app.db, message.author.id).await?;
    runs::handle_request(app, discord, guild_id, message, recent).await
}

fn is_user_message(message: &serenity::Message) -> bool {
    matches!(
        message.kind,
        serenity::MessageType::Regular | serenity::MessageType::InlineReply
    )
}

fn replies_to_someone_else(message: &serenity::Message) -> bool {
    message
        .referenced_message
        .as_deref()
        .is_some_and(|referenced| referenced.author.id != message.author.id)
}

// Discord counts a reply to the bot as a mention, but only a typed one gets it to answer while the team is helping.
fn calls_bot(
    discord: &serenity::Context,
    message: &serenity::Message,
    guild_id: serenity::GuildId,
) -> bool {
    let bot_id = discord.cache.current_user().id;
    let replies_to_bot = message
        .referenced_message
        .as_deref()
        .is_some_and(|referenced| referenced.author.id == bot_id);
    chat::mentions_bot(discord, message, guild_id, bot_id)
        && (!replies_to_bot || message.content.contains(&format!("<@{bot_id}>")))
}
