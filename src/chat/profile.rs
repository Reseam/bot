use std::sync::Arc;

use tracing::error;

use super::{Run, prompt};
use crate::settings;
use crate::tools::{self, ToolSet};

pub struct Profile {
    pub system: String,
    pub tools: fn(&Arc<Run>) -> ToolSet,
    pub max_turns: u32,
}

impl Profile {
    pub(super) async fn assistant(run: &Run) -> Self {
        let personality = settings::personality(&run.app.db, run.guild_id)
            .await
            .unwrap_or_else(|error| {
                error!(error = %format!("{error:#}"), guild_id = %run.guild_id, "failed to read personality");
                None
            });
        Self {
            system: prompt::system(run, personality.as_deref()),
            tools: tools::for_run,
            max_turns: run.app.config.agent.max_turns,
        }
    }
}
