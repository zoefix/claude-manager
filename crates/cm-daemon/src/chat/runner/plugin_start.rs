//! A plugin's conversation in a folder its account's Claude Code was never told to trust
//! (`docs/plugins.md`〈插件開的對話〉): Claude Code first asks whether to trust the folder, which
//! is the person's to answer, never the daemon's nor the plugin's. Until its plugin says `hello`
//! the runner looks at the screen (`start_prompt.rs`); once the question shows, `claude` ends and
//! the conversation with it, refused with `folder_not_trusted`, which the plugin hears on its next
//! call about it (`plugin_chats::check_owner`). An ended conversation takes none of the plugin's
//! room.

use cm_chat::conversation::{Fact, Input};

use super::Runner;

impl Runner {
    /// A plugin's `claude` asks whether to trust its folder: that ends it.
    pub(super) async fn end_untrusted(&mut self) {
        tracing::warn!(host = %self.host.id, "a plugin's conversation is in a folder Claude Code does not trust yet; it ended unanswered");
        self.refused = Some(cm_proto::ErrorCode::FolderNotTrusted);
        // The runner ends it itself: nothing starts it again, and no later word replaces why.
        if let Some(link) = &mut self.terminal {
            link.is_over = true;
            link.stop();
        }
        self.pending
            .push_back(Input::Fact(Fact::ProgramExited { is_failure: true }));
        self.drain().await;
        self.after_input();
    }
}
