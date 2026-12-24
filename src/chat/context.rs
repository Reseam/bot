use anyhow::{Context, Result};
use futures::future::join_all;
use poise::serenity_prelude as serenity;

use super::format::{
    channel_name, format_header, format_message, format_messages, replace_mentions,
};
use crate::App;
use crate::attachments::{self, Loaded};
use crate::llm::{ContentPart, ImageUrl, Message, UserContent};

pub struct ContextInput {
    pub before: serenity::MessageId,
    pub addressed_id: serenity::MessageId,
    pub timestamp: serenity::Timestamp,
    pub content: String,
    pub mentions: Vec<serenity::User>,
    pub attachments: Vec<serenity::Attachment>,
    pub referenced: Option<Box<serenity::Message>>,
}

impl From<&serenity::Message> for ContextInput {
    fn from(message: &serenity::Message) -> Self {
        Self {
            before: message.id,
            addressed_id: message.id,
            timestamp: message.timestamp,
            content: message.content.clone(),
            mentions: message.mentions.clone(),
            attachments: message.attachments.clone(),
            referenced: message.referenced_message.clone(),
        }
    }
}

pub async fn build(
    app: &App,
    discord: &serenity::Context,
    channel_id: serenity::ChannelId,
    invoker: &serenity::Member,
    include_history: bool,
    vision: bool,
    input: ContextInput,
) -> Result<Vec<Message>> {
    let guild_id = invoker.guild_id;
    let history = if include_history {
        recent_history(app, discord, channel_id, input.before).await?
    } else {
        Vec::new()
    };

    let mut context_text = format_messages(discord, guild_id, &history);
    if let Some(referenced) = input.referenced.as_deref()
        && !history.iter().any(|message| message.id == referenced.id)
    {
        if !context_text.is_empty() {
            context_text.push_str("\n\n");
        }
        context_text.push_str("Referenced message outside recent history:\n");
        context_text.push_str(&format_message(discord, guild_id, referenced));
    }
    Ok(vec![
        addressed_message(
            app,
            discord,
            channel_id,
            invoker,
            vision,
            input,
            context_text,
        )
        .await,
    ])
}

pub async fn continue_conversation(
    app: &App,
    discord: &serenity::Context,
    channel_id: serenity::ChannelId,
    invoker: &serenity::Member,
    last_message_id: serenity::MessageId,
    vision: bool,
    input: ContextInput,
) -> Result<Message> {
    let guild_id = invoker.guild_id;
    let mut history = recent_history(app, discord, channel_id, input.before).await?;
    history.retain(|message| message.id > last_message_id);
    let new_messages = format_messages(discord, guild_id, &history);
    let context_text = if new_messages.is_empty() {
        String::new()
    } else {
        format!("NEW MESSAGES SINCE THE LAST REPLY:\n{new_messages}")
    };
    Ok(addressed_message(
        app,
        discord,
        channel_id,
        invoker,
        vision,
        input,
        context_text,
    )
    .await)
}

async fn recent_history(
    app: &App,
    discord: &serenity::Context,
    channel_id: serenity::ChannelId,
    before: serenity::MessageId,
) -> Result<Vec<serenity::Message>> {
    let limit = app.config.agent.history_messages;
    if limit == 0 {
        return Ok(Vec::new());
    }
    let mut history = channel_id
        .messages(
            discord,
            serenity::GetMessages::new().before(before).limit(limit),
        )
        .await
        .context("failed to fetch channel history")?;
    history.reverse();
    Ok(history)
}

pub async fn addressed_message(
    app: &App,
    discord: &serenity::Context,
    channel_id: serenity::ChannelId,
    invoker: &serenity::Member,
    vision: bool,
    input: ContextInput,
    mut context_text: String,
) -> Message {
    if !context_text.is_empty() {
        context_text.push_str("\n\n");
    }
    let channel = channel_name(discord, invoker.guild_id, channel_id)
        .unwrap_or_else(|| "unknown-channel".to_owned());
    context_text.push_str(&format!(
        "MESSAGE ADDRESSED TO BOT in #{channel} ({channel_id}):\n"
    ));
    context_text.push_str(&format_header(
        &input.timestamp,
        invoker.display_name(),
        &invoker.user.name,
        invoker.user.id,
        input.addressed_id,
        input.referenced.as_deref().map(|message| message.id),
    ));
    context_text.push('\n');
    context_text.push_str(&replace_mentions(
        discord,
        invoker.guild_id,
        &input.content,
        &input.mentions,
    ));

    let referenced_attachments = input
        .referenced
        .as_deref()
        .map(|message| message.attachments.as_slice())
        .unwrap_or_default();
    let attachments = input
        .attachments
        .iter()
        .chain(referenced_attachments)
        .collect();
    let mut parts = vec![ContentPart::Text { text: context_text }];
    parts.extend(attachment_parts(app, attachments, vision).await);
    Message::User {
        content: UserContent::from_parts(parts),
    }
}

async fn attachment_parts(
    app: &App,
    attachments: Vec<&serenity::Attachment>,
    vision: bool,
) -> Vec<ContentPart> {
    let loaded = join_all(
        attachments
            .iter()
            .map(|attachment| attachments::load(&app.http, attachment, vision)),
    )
    .await;
    loaded
        .into_iter()
        .map(|item| match item {
            Loaded::Image(image) => ContentPart::ImageUrl {
                image_url: ImageUrl {
                    url: image.data_url(),
                },
            },
            Loaded::Text { name, text } => {
                let fence = if text.contains("```") { "````" } else { "```" };
                ContentPart::Text {
                    text: format!("\n[attachment: {name}]\n{fence}\n{text}\n{fence}"),
                }
            }
            Loaded::Unsupported { name, reason } => ContentPart::Text {
                text: format!("\n[attachment: {name}, unavailable: {reason}]"),
            },
        })
        .collect()
}

pub async fn steering_message(
    app: &App,
    content: &str,
    attachments: &[serenity::Attachment],
    vision: bool,
) -> Message {
    let mut parts = vec![ContentPart::Text {
        text: content.to_owned(),
    }];
    parts.extend(attachment_parts(app, attachments.iter().collect(), vision).await);
    Message::User {
        content: UserContent::from_parts(parts),
    }
}
