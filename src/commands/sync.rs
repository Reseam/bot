use anyhow::{Context as _, Result};

use crate::support::playbook;
use crate::{Data, Error};

type Context<'a> = poise::Context<'a, Data, Error>;

#[poise::command(
    slash_command,
    guild_only,
    ephemeral,
    check = "crate::access::team_only"
)]
pub async fn sync(ctx: Context<'_>) -> Result<()> {
    let guild_id = ctx.guild_id().context("sync command has no guild")?;
    ctx.defer_ephemeral()
        .await
        .context("failed to acknowledge the sync command")?;
    let count = playbook::sync(ctx.data(), ctx.serenity_context(), guild_id).await?;
    ctx.send(
        poise::CreateReply::new()
            .content(format!("Synced {count} messages."))
            .ephemeral(true),
    )
    .await
    .context("failed to confirm the sync")?;
    Ok(())
}
