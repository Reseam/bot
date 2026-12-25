use std::sync::Arc;

use anyhow::{Context, Result};
use poise::serenity_prelude as serenity;
use tracing::error;

use super::threads::{self, State, Thread};
use super::tools::Request;
use super::{history, prompt, tools};
use crate::access::{self, Tier};
use crate::chat::context::{self, ContextInput};
use crate::chat::{self, Profile, RunRequest};
use crate::llm::{Message, Model};
use crate::text::truncate_chars;
use crate::{App, conversations, settings};

const MAX_TURNS: u32 = 15;
const TITLE_LIMIT: usize = 90;

pub async fn handle_request(
    app: &Arc<App>,
    discord: &serenity::Context,
    guild_id: serenity::GuildId,
    message: &serenity::Message,
    recent: Option<Thread>,
) -> Result<()> {
    let model = chat::guild_model(app, guild_id, Tier::Member).await;
    let invoker = fetch_author(discord, message).await?;
    let input = context::addressed_message(
        app,
        discord,
        message.channel_id,
        &invoker,
        model.config.vision,
        ContextInput::from(message),
        history::before_report(discord, guild_id, message).await?,
    )
    .await;
    let thread_messages = match &recent {
        Some(thread) => Some(history::latest(discord, guild_id, thread.id).await?),
        None => None,
    };
    let system = prompt::for_help_channel(
        &system_prompt(app, guild_id).await?,
        thread_messages.as_deref(),
    );
    match tools::read_request(&model, &system, &input, recent).await? {
        Some(Request::New { title }) => {
            open(app, discord, message, &title, invoker, model, input).await
        }
        Some(Request::FollowUp(thread)) => {
            follow_up(app, discord, guild_id, message, &thread).await
        }
        None => Ok(()),
    }
}

async fn follow_up(
    app: &Arc<App>,
    discord: &serenity::Context,
    guild_id: serenity::GuildId,
    message: &serenity::Message,
    thread: &Thread,
) -> Result<()> {
    let already_answering = app.runs.get_conversation(thread.conversation_id).is_some();
    let place = if thread.state == State::Team {
        format!(
            "The team is helping you in <#{}>. Please write there.",
            thread.id
        )
    } else {
        answer(app, discord, guild_id, thread, message).await?;
        format!("I'm answering in <#{}>.", thread.id)
    };
    if !already_answering {
        message
            .reply(discord, place)
            .await
            .context("failed to point to a help thread")?;
    }
    Ok(())
}

async fn open(
    app: &Arc<App>,
    discord: &serenity::Context,
    message: &serenity::Message,
    title: &str,
    invoker: serenity::Member,
    model: Arc<Model>,
    input: Message,
) -> Result<()> {
    let channel = message
        .channel_id
        .create_thread_from_message(
            discord,
            message.id,
            serenity::CreateThread::new(truncate_chars(title, TITLE_LIMIT))
                .auto_archive_duration(serenity::AutoArchiveDuration::OneDay),
        )
        .await
        .context("failed to create a help thread")?;
    channel
        .id
        .add_thread_member(discord, invoker.user.id)
        .await
        .context("failed to add the member to their help thread")?;
    let conversation_id =
        conversations::create(&app.db, invoker.guild_id, channel.id, invoker.user.id).await?;
    let thread = threads::create(&app.db, channel.id, invoker.user.id, conversation_id).await?;
    launch(app, discord, &thread, invoker, model, input).await
}

pub async fn answer(
    app: &Arc<App>,
    discord: &serenity::Context,
    guild_id: serenity::GuildId,
    thread: &Thread,
    message: &serenity::Message,
) -> Result<()> {
    threads::set_state(&app.db, thread.id, State::Active).await?;
    if let Some(run) = app.runs.get_conversation(thread.conversation_id) {
        let steering = context::steering_message(
            app,
            &message.content,
            &message.attachments,
            run.model.config.vision,
        )
        .await;
        if run.steer(steering) {
            return Ok(());
        }
    }
    let model = chat::guild_model(app, guild_id, Tier::Member).await;
    let invoker = fetch_author(discord, message).await?;
    let missed = match thread.state {
        State::Team => history::since_last_answer(discord, guild_id, message).await?,
        State::Active | State::Closed => String::new(),
    };
    let context_text = if access::is_staff(&app.config, invoker.user.id, &invoker.roles) {
        format!("{missed}\n\n{}", prompt::FROM_THE_TEAM)
    } else {
        missed
    };
    let input = context::addressed_message(
        app,
        discord,
        message.channel_id,
        &invoker,
        model.config.vision,
        ContextInput::from(message),
        context_text,
    )
    .await;
    launch(app, discord, thread, invoker, model, input).await
}

async fn launch(
    app: &Arc<App>,
    discord: &serenity::Context,
    thread: &Thread,
    invoker: serenity::Member,
    model: Arc<Model>,
    input: Message,
) -> Result<()> {
    let guild_id = invoker.guild_id;
    let lock = app.runs.lock(thread.conversation_id).await;
    let conversation = conversations::load(&app.db, thread.conversation_id).await?;
    let mut transcript = conversation.transcript;
    transcript.push(input);
    let request = RunRequest {
        conversation_id: thread.conversation_id,
        lock,
        guild_id,
        channel_id: thread.id,
        reply_to: None,
        invoker,
        model,
        transcript,
        prompt_prefix: conversation.prompt_prefix,
        sandbox_image: None,
        profile: Some(Profile {
            system: system_prompt(app, guild_id).await?,
            tools: tools::for_run,
            max_turns: MAX_TURNS,
        }),
    };
    let (app, discord, thread_id) = (app.clone(), discord.clone(), thread.id);
    tokio::spawn(async move {
        chat::run(app.clone(), discord.clone(), request).await;
        if let Err(error) = archive_if_solved(&app, &discord, thread_id).await {
            error!(error = %format!("{error:#}"), %thread_id, "failed to archive a solved help thread");
        }
    });
    Ok(())
}

async fn system_prompt(app: &App, guild_id: serenity::GuildId) -> Result<String> {
    let playbook = settings::playbook(&app.db, guild_id).await?;
    let releases = settings::latest_releases(&app.db, guild_id).await?;
    Ok(prompt::system(&playbook, releases.as_deref()))
}

async fn archive_if_solved(
    app: &App,
    discord: &serenity::Context,
    thread_id: serenity::ChannelId,
) -> Result<()> {
    let thread = threads::get(&app.db, thread_id).await?;
    if thread.is_some_and(|thread| thread.state == State::Closed) {
        thread_id
            .edit_thread(discord, serenity::EditThread::new().archived(true))
            .await
            .context("failed to archive the thread")?;
    }
    Ok(())
}

async fn fetch_author(
    discord: &serenity::Context,
    message: &serenity::Message,
) -> Result<serenity::Member> {
    message
        .member(discord)
        .await
        .context("failed to fetch help message author")
}
