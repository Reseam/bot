use std::slice;
use std::sync::Arc;

use anyhow::{Context, Result, bail};
use poise::serenity_prelude as serenity;
use schemars::JsonSchema;
use serde::Deserialize;
use tokio_util::sync::CancellationToken;

use super::threads::{self, State, Thread};
use super::{alerts, source};
use crate::chat::Run;
use crate::llm::{Message, Model, ToolChoice, ToolSpec};
use crate::settings;
use crate::text::truncate_chars;
use crate::tools::{Tool, ToolOutput, ToolSet, parameters};

const SUMMARY_LIMIT: usize = 1_500;
const USE_THREAD: &str = "use_thread";

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Escalate {
    /// What happens, in one sentence
    problem: String,
    /// App with its version and the patches version
    app: String,
    /// Phone model and Android version
    phone: String,
    /// Fixes they already tried, in a few words
    tried: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Resolve {}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct FailedFix {
    /// The playbook line with the fix, copied exactly
    rule: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct OpenThread {
    /// At most 8 words, in English
    title: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct UseThread {}

pub enum Request {
    New { title: String },
    FollowUp(Thread),
}

pub async fn read_request(
    model: &Model,
    system: &str,
    message: &Message,
    recent: Option<Thread>,
) -> Result<Option<Request>> {
    let mut specs = vec![ToolSpec {
        name: "open_thread".to_owned(),
        description: "Open a new help thread for this person. You answer them there.".to_owned(),
        parameters: parameters::<OpenThread>(),
    }];
    if recent.is_some() {
        specs.push(ToolSpec {
            name: USE_THREAD.to_owned(),
            description: "Answer in the help thread they already have.".to_owned(),
            parameters: parameters::<UseThread>(),
        });
    }
    let completion = model
        .complete(
            system,
            slice::from_ref(message),
            &specs,
            ToolChoice::Auto,
            &CancellationToken::new(),
            |_| {},
        )
        .await
        .context("failed to read a help request")?;
    let Some(call) = completion.message.tool_calls.first() else {
        return Ok(None);
    };
    if let Some(thread) = recent
        && call.function.name == USE_THREAD
    {
        return Ok(Some(Request::FollowUp(thread)));
    }
    let OpenThread { title } = serde_json::from_str(&call.function.arguments)
        .context("the model opened a help thread without a title")?;
    Ok(Some(Request::New { title }))
}

pub fn for_run(run: &Arc<Run>) -> ToolSet {
    ToolSet::new(vec![
        Tool::new(
            "search_source",
            "Search the source of the latest stable Reseam Manager or patches release with a case-insensitive regular expression. Prints path:line:text. Start with scope names and a few single words joined with |, such as cards|layout; use scope code only to see defaults or how something works.",
            run.clone(),
            search_source,
        ),
        Tool::new(
            "read_source",
            "Read part of a file from the latest stable Reseam Manager or patches release.",
            run.clone(),
            read_source,
        ),
        Tool::new(
            "escalate",
            "Hand this thread to the Reseam team. It posts these details in the thread, pings them once, and you stop answering here until they hand it back.",
            run.clone(),
            escalate,
        ),
        Tool::new(
            "resolve",
            "Mark this thread solved. It closes after your answer. Use it only when the person said it works.",
            run.clone(),
            resolve,
        ),
        Tool::new(
            "report_failed_fix",
            "Record that a fix from the playbook did not work for this person.",
            run.clone(),
            report_failed_fix,
        ),
    ])
}

async fn search_source(run: Arc<Run>, arguments: source::Search) -> Result<ToolOutput> {
    source::search(&run.app.config.data_dir, &run.cancel, &arguments)
        .await
        .map(ToolOutput::text)
}

async fn read_source(run: Arc<Run>, arguments: source::Read) -> Result<ToolOutput> {
    source::read(&run.app.config.data_dir, &run.cancel, &arguments)
        .await
        .map(ToolOutput::text)
}

async fn escalate(run: Arc<Run>, arguments: Escalate) -> Result<ToolOutput> {
    let Escalate {
        problem,
        app,
        phone,
        tried,
    } = arguments;
    if current_thread(&run).await?.state == State::Team {
        bail!("the team already has this thread");
    }
    let owners = &run.app.config.access.owner_ids;
    let mentions = owners
        .iter()
        .map(|id| format!("<@{id}> "))
        .collect::<String>();
    let summary =
        format!("**Problem:** {problem}\n**App:** {app}\n**Phone:** {phone}\n**Tried:** {tried}");
    let summary = truncate_chars(&summary, SUMMARY_LIMIT);
    run.channel_id
        .send_message(
            &run.discord,
            serenity::CreateMessage::new()
                .content(format!("{mentions}\n{summary}"))
                .allowed_mentions(serenity::CreateAllowedMentions::new().users(owners)),
        )
        .await
        .context("failed to ping the team")?;
    threads::set_state(&run.app.db, run.channel_id, State::Team).await?;
    Ok(ToolOutput::text("The team was pinged in this thread."))
}

async fn resolve(run: Arc<Run>, _arguments: Resolve) -> Result<ToolOutput> {
    threads::set_state(&run.app.db, run.channel_id, State::Closed).await?;
    Ok(ToolOutput::text("The thread closes after your answer."))
}

async fn report_failed_fix(run: Arc<Run>, arguments: FailedFix) -> Result<ToolOutput> {
    let rule = plain_text(&arguments.rule);
    let playbook = settings::playbook(&run.app.db, run.guild_id).await?;
    if !playbook.lines().any(|line| plain_text(line) == rule) {
        bail!("copy one full line from the playbook exactly");
    }
    let thread = current_thread(&run).await?;
    let failing = alerts::record_failure(&run.app.db, &rule, thread.user_id, thread.id).await?;
    if let Some(threads) = failing {
        let links = threads
            .iter()
            .map(|id| format!("<#{id}> "))
            .collect::<String>();
        let alert = format!(
            "This fix failed for {} people in 24 hours:\n> {rule}\n{links}",
            threads.len()
        );
        alerts::post(&run.app, &run.discord, &alert).await?;
    }
    Ok(ToolOutput::text("Recorded."))
}

fn plain_text(line: &str) -> String {
    line.replace("**", "")
        .trim()
        .trim_start_matches("- ")
        .to_owned()
}

async fn current_thread(run: &Run) -> Result<Thread> {
    threads::get(&run.app.db, run.channel_id)
        .await?
        .context("this is not a help thread")
}
