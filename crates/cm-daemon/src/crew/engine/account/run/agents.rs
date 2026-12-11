//! An account's conversation's subagents, as its task panel (`chat.desktop`) has them: the task
//! list shows them as it shows a program's.

use super::super::super::Output;
use super::Run;
use crate::crew::run::of_panel;

impl Run<'_> {
    /// Says the panel's subagents each time it may have changed; the crew keeps what is new.
    pub(super) async fn agents(&mut self) {
        let Ok(desktop) = self.launched.live.runner.desktop().await else {
            return;
        };
        let agents = of_panel(&desktop.tasks);
        if !agents.is_empty() {
            self.say(Output::Agents(agents)).await;
        }
    }
}
