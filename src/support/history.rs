use anyhow::Result;
use poise::serenity_prelude as serenity;

use crate::chat::format::format_messages;
use crate::discord::History;

const REPORT_WINDOW_SECS: i64 = 10 * 60;
const THREAD_MESSAGES: usize = 8;

pub async fn before_report(
    discord: &serenity::Context,
    guild_id: serenity::GuildId,
    message: &serenity::Message,
) -> Result<String> {
    let cutoff = message.timestamp.unix_timestamp() - REPORT_WINDOW_SECS;
    let mut messages = History::before(message.channel_id, Some(message.id))
        .next_page(discord)
        .await?;
    messages.retain(|earlier| {
        earlier.author.id == message.author.id && earlier.timestamp.unix_timestamp() > cutoff
    });
    Ok(section(
        "EARLIER MESSAGES FROM THE SAME PERSON",
        discord,
        guild_id,
        messages,
    ))
}

pub async fn latest(
    discord: &serenity::Context,
    guild_id: serenity::GuildId,
    id: serenity::ChannelId,
) -> Result<String> {
    let mut messages = History::before(id, None).next_page(discord).await?;
    messages.truncate(THREAD_MESSAGES);
    Ok(section("THEIR HELP THREAD", discord, guild_id, messages))
}

pub async fn since_last_answer(
    discord: &serenity::Context,
    guild_id: serenity::GuildId,
    message: &serenity::Message,
) -> Result<String> {
    let bot_id = discord.cache.current_user().id;
    let messages = History::before(message.channel_id, Some(message.id))
        .next_page(discord)
        .await?
        .into_iter()
        .take_while(|earlier| earlier.author.id != bot_id)
        .collect();
    Ok(section(
        "MESSAGES WHILE THE TEAM WAS HELPING",
        discord,
        guild_id,
        messages,
    ))
}

fn section(
    title: &str,
    discord: &serenity::Context,
    guild_id: serenity::GuildId,
    mut newest_first: Vec<serenity::Message>,
) -> String {
    if newest_first.is_empty() {
        return String::new();
    }
    newest_first.reverse();
    format!(
        "{title}:\n{}",
        format_messages(discord, guild_id, &newest_first)
    )
}
