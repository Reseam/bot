use anyhow::Result;
use poise::serenity_prelude as serenity;

use crate::attachments::{self, Loaded};
use crate::discord::History;
use crate::{App, settings};

pub async fn sync(
    app: &App,
    discord: &serenity::Context,
    guild_id: serenity::GuildId,
) -> Result<usize> {
    let mut messages = History::all(discord, app.config.support()?.playbook_channel_id).await?;
    messages.retain(|message| !message.author.bot);
    let mut rules = Vec::new();
    for message in &messages {
        rules.push(message.content.clone());
        for attachment in &message.attachments {
            if let Loaded::Text { text, .. } = attachments::load(&app.http, attachment, false).await
            {
                rules.push(text);
            }
        }
    }
    settings::set_playbook(&app.db, guild_id, &rules.join("\n\n")).await?;
    Ok(messages.len())
}
