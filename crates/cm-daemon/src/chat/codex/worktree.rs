//! The worktree a conversation begins in. Codex makes none itself, so its relay does, where Claude
//! Code would and under the same names, before the server hears of the conversation
//! (`guest/codex/worktrees.py`). One that is taken up goes back to its own by itself.

use cm_chat::conversation::SessionWorktree;
use serde_json::Value;

use super::lines::text;
use super::runner::CodexRunner;
use crate::chat::runner::config::{LaunchStart, WorktreeLaunch};
use crate::chat::worktree_paths::{is_surely_worktree, launched_worktree};

impl CodexRunner {
    /// The one the relay is to open. Where it named one itself, that is asked for only while it is
    /// there for certain: else another is made, as first chosen.
    pub(super) async fn worktree_to_open(&mut self) -> Option<WorktreeLaunch> {
        if matches!(self.config.start, LaunchStart::Resume { .. }) {
            return None;
        }
        if let Some(path) = self.config.made_worktree.clone()
            && !is_surely_worktree(path).await
        {
            tracing::info!(host = %self.host.id, "the worktree a conversation with Codex started in is not found; it starts in another");
            self.config.forget_made_worktree();
        }
        self.config.launch.worktree.clone()
    }

    /// The relay has it open. Where nobody had chosen a name for it, the conversation, started
    /// again before anything was said in it, opens the same one.
    pub(super) fn note_worktree(&mut self, line: &Value) {
        let launch = self.config.launch.worktree.as_ref();
        if launch.is_none_or(|launch| launch.name.is_some()) {
            return;
        }
        if let Some((path, name)) = text(line, "path").zip(text(line, "name")) {
            self.config.opens_again(SessionWorktree {
                path: path.to_owned(),
                name: name.to_owned(),
                branch: text(line, "branch").map(str::to_owned),
            });
        }
    }

    /// The name of the one the conversation works in; none where that is the tab's own folder.
    pub(super) fn worktree(&self) -> Option<String> {
        let folder = self.folder.as_deref()?;
        let cwd = self.conversation.cwd();
        let found = launched_worktree(cwd, folder, None).filter(|_| cwd != folder);
        found.map(|(_, name)| name)
    }
}
