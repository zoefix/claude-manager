//! What a conversation tells of itself, by the names [`crate::conversation::Conversation`] uses.

use cm_chat_proto::desktop::DesktopRunningTask;
use cm_chat_proto::{ChatControls, ChatItem, ChatRef, Timestamp};

use super::{CodexConversation, Phase};
use crate::codex::{CodexEffects, CodexRefusal};
use crate::conversation::tasks::running_tasks;
use crate::conversation::{Log, SwitchReport, Task, WantedSwitch};

impl CodexConversation {
    pub fn chat(&self) -> &ChatRef {
        &self.chat
    }

    pub fn log(&self) -> &Log {
        &self.log
    }

    pub fn title(&self) -> &str {
        &self.title
    }

    /// The folder it works in, as Linux names it.
    pub fn cwd(&self) -> &str {
        self.folder.now()
    }

    /// Its log has ended, with `Ended`.
    pub fn is_ended(&self) -> bool {
        matches!(self.phase, Phase::Ended(_))
    }

    /// Why the official server did not open the conversation; none while it did, or may yet.
    pub fn refusal(&self) -> Option<CodexRefusal> {
        self.refusal.clone()
    }

    /// Where `thread/turns/list` goes on with the turns older than those read when the
    /// conversation was last taken up; none when there are none older.
    pub fn older_cursor(&self) -> Option<&str> {
        self.older.as_deref()
    }

    /// The subagents and commands still running, as the app's sidebar lists them
    /// (`chat.tasks`).
    pub fn running_tasks(&self) -> Vec<DesktopRunningTask> {
        running_tasks(self.tasks())
    }

    /// Everything the panel lists, in the order it began.
    pub(super) fn tasks(&self) -> Vec<&Task> {
        let subagents = self.subagents.tasks().iter();
        let mut tasks: Vec<&Task> = subagents.chain(self.running.tasks()).collect();
        tasks.sort_by_key(|task| task.started_at);
        tasks
    }

    /// A turn ended and nobody has seen the conversation since.
    pub fn has_unseen_end(&self) -> bool {
        self.turn.is_end_unseen()
    }

    /// `chat.seen`, and the status that says so.
    pub fn seen(&mut self, now: Timestamp) -> CodexEffects {
        self.now = now;
        self.turn.is_seen();
        if !self.is_ended() {
            self.refresh();
        }
        self.take_effects()
    }

    /// Item `item` as memory holds it now, its whole text aside.
    pub fn item(&self, item: &str) -> Option<&ChatItem> {
        self.items.get(item).map(|entry| &entry.item)
    }

    /// The official id of the turn a person's message opened.
    pub fn reference_of(&self, item: &str) -> Option<&str> {
        self.items.get(item)?.reference.as_deref()
    }

    pub fn chat_controls(&self) -> ChatControls {
        self.controls.view()
    }

    /// The speed the person chose, to be kept with the conversation; none while nobody did.
    pub fn chosen_tier(&self) -> Option<&str> {
        self.controls.chosen_tier()
    }

    /// What to ask another conversation for, so that it runs on what this one does.
    pub fn own_choice(&self) -> WantedSwitch {
        self.controls.own_choice()
    }

    /// Whether the next turn is known to run on something else than `wanted`.
    pub fn differs_from(&self, wanted: &WantedSwitch) -> bool {
        self.controls.differs_from(wanted)
    }

    /// What the last switch asked for came to; none when none was.
    pub fn switch_report(&self) -> Option<&SwitchReport> {
        self.controls.switch_report()
    }

    /// The last switch asked for, while it waits, or where it came to nothing.
    pub fn unmet_switch(&self) -> Option<&SwitchReport> {
        self.controls.unmet_switch()
    }

    /// The switch as it failed after whoever asked was told that it waits; once.
    pub fn take_failed_switch(&mut self) -> Option<SwitchReport> {
        self.controls.take_failed_switch()
    }
}
