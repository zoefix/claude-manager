//! An account's `~/.claude/CLAUDE.md` and `~/.codex/AGENTS.md` inside Linux.

use cm_model::Provider;
use cm_proto::{ApiError, ClaudeInstructions};

use super::{RealAccount, mapping};

impl RealAccount {
    pub(crate) async fn instructions(&self, of: Provider) -> Result<ClaudeInstructions, ApiError> {
        self.runtime
            .instructions(of)
            .await
            .map(view)
            .map_err(|error| mapping::instance_error(error, &self.command()))
    }

    pub(crate) async fn save_instructions(
        &self,
        of: Provider,
        content: String,
        revision: Option<String>,
    ) -> Result<ClaudeInstructions, ApiError> {
        self.runtime
            .save_instructions(of, content, revision)
            .await
            .map(view)
            .map_err(|error| mapping::instance_error(error, &self.command()))
    }
}

fn view(found: cm_instance::Instructions) -> ClaudeInstructions {
    ClaudeInstructions {
        revision: found.revision(),
        path: found.path,
        content: found.content.unwrap_or_default(),
        max_bytes: u32::try_from(cm_instance::MAX_INSTRUCTIONS_BYTES)
            .expect("the limit fits in 32 bits"),
    }
}
