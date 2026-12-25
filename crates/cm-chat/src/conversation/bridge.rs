//! The bridge's messages, the processes' lifecycle and the screen's observations, routed to the
//! rules they concern. What the bridge says before `hello` starts `claude`; what follows `hello`
//! asks the plugin for what the session offers (`bridgeSession.ts`).

use cm_chat_proto::desktop::DesktopWorktreeBase;
use cm_chat_proto::{CardState, ChatEndReason, ItemBody, WorktreeChange};

use super::input::{Fact, Observation};
use super::items::Entry;
use super::timers::Purpose;
use super::{Conversation, Phase, Request, new_item};
use crate::wire::{BridgeCommand, BridgeEvent, BridgeMessage, Hello, Ready, WorktreeBase};

/// A bridge not ready by then is taken for failed; the account may be booting.
const READY_WAIT_MS: u64 = 180_000;
/// The plugin's own protocol, as its `hello` says it.
const PLUGIN_PROTOCOL: f64 = 2.0;
const TESTED_MAJOR: u32 = 2;
const TESTED_MINOR: u32 = 1;
const OLDEST_TESTED_PATCH: u32 = 325;

/// The CLI versions the chat was tried with; any other gets the terminal alone.
pub(super) fn is_supported_cli(version: Option<&str>) -> bool {
    let Some(version) = version else {
        return false;
    };
    let mut parts = version.splitn(3, '.');
    let mut number = |is_last: bool| -> Option<u32> {
        let part = parts.next()?;
        let digits: String = if is_last {
            part.chars().take_while(char::is_ascii_digit).collect()
        } else {
            part.to_owned()
        };
        (!digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit()))
            .then(|| digits.parse().ok())
            .flatten()
    };
    matches!(
        (number(false), number(false), number(true)),
        (Some(TESTED_MAJOR), Some(TESTED_MINOR), Some(patch)) if patch >= OLDEST_TESTED_PATCH
    )
}

/// The session has moved on from whatever it waited for in the terminal.
fn ends_attention(message: &BridgeMessage) -> bool {
    match message {
        BridgeMessage::Permission(_) => true,
        BridgeMessage::Event { event } => matches!(
            event,
            BridgeEvent::ToolEnd { .. } | BridgeEvent::TurnEnd { .. } | BridgeEvent::Text { .. }
        ),
        _ => false,
    }
}

impl Conversation {
    /// A turn or `hello` names a session other than this one's: the same `claude` goes on as
    /// another conversation.
    pub(super) fn is_session_change(&self, input: &super::Input) -> bool {
        let super::Input::Bridge { line, message } = input else {
            return false;
        };
        if *line <= self.last_line || !self.is_named || self.is_ended() {
            return false;
        }
        let session = match message {
            BridgeMessage::Event {
                event: BridgeEvent::TurnStart { session, .. },
            } => session.as_deref(),
            BridgeMessage::Hello(hello) => hello.session.as_deref(),
            _ => None,
        };
        session.is_some_and(|session| !session.eq_ignore_ascii_case(&self.chat.session))
    }

    pub(super) fn on_bridge(&mut self, line: u64, message: BridgeMessage) {
        if line <= self.last_line {
            return;
        }
        self.last_line = line;
        if self.is_ended() {
            return;
        }
        let is_over = ends_attention(&message);
        match message {
            BridgeMessage::Ready(ready) => self.on_ready(ready),
            BridgeMessage::Failed { .. } => {
                self.fall_back(
                    ChatEndReason::Failed,
                    CardState::InTerminal { is_expired: false },
                );
                self.request(Request::CloseBridge);
            }
            BridgeMessage::Hello(hello) => self.on_hello(hello),
            BridgeMessage::Permission(request) => self.on_permission(request),
            BridgeMessage::PermissionCancel { id, reason } => {
                self.on_permission_cancel(&id, reason);
            }
            BridgeMessage::AnswerRefused { id } => self.on_answer_refused(&id),
            BridgeMessage::ImageSaved { id, path } => self.on_image_saved(&id, &path),
            BridgeMessage::ImageFailed { id, .. } => self.on_image_failed(&id),
            BridgeMessage::Answered {
                id,
                decision,
                label,
            } => self.on_answered(&id, decision, label.as_deref()),
            BridgeMessage::Event { event } => self.on_event(&event),
            // Sub-sessions' requests, files, notes, history and worktrees are the daemon's own.
            _ => {}
        }
        if is_over {
            self.set_attention(None);
        }
        self.follow_handover();
        if self.plan_follow.is_some() {
            self.check_plan_follow();
        }
    }

    fn on_ready(&mut self, ready: Ready) {
        if self.phase != Phase::Starting {
            return;
        }
        self.timers.cancel(Purpose::Ready);
        if !is_supported_cli(ready.cli.as_deref()) {
            self.fall_back(
                ChatEndReason::Unsupported,
                CardState::InTerminal { is_expired: false },
            );
            self.request(Request::CloseBridge);
            return;
        }
        self.phase = Phase::Waiting;
        // Written under its id already, though nothing kept said so.
        self.has_past |= ready.claimed;
        let desktop = self.desktop_mut();
        desktop.cli = ready.cli.clone();
        desktop.org.marketplace = ready.marketplace;
        desktop.org.uses_plugin_dir = ready.plugin_dir.is_some();
        self.request(Request::StartClaude(ready));
    }

    fn on_hello(&mut self, hello: Hello) {
        if hello.protocol != PLUGIN_PROTOCOL || !is_supported_cli(Some(&hello.cli)) {
            self.fall_back(
                ChatEndReason::Unsupported,
                CardState::InTerminal { is_expired: false },
            );
            self.request(Request::CloseBridge);
            return;
        }
        if let Some(session) = &hello.session
            && !self.is_named
        {
            self.chat.session = session.to_ascii_lowercase();
            self.is_named = true;
            self.alias = None;
        }
        if self.relaunch.is_some() {
            self.relaunched(hello.model.clone());
        } else if self.phase != Phase::Active {
            self.phase = Phase::Active;
            self.controls.model = hello.model.clone();
            // The plugin reads the saved default; `--effort` is what the session took.
            self.controls.effort = self.launched_effort.clone().or(hello.effort.clone());
            self.controls.picked_model = self.launched_model.clone();
        }
        self.has_hello = true;
        self.trust = None;
        self.await_first_mode();
        let desktop = self.desktop_mut();
        desktop.cli = Some(hello.cli);
        desktop.org.plugin_version = hello.plugin;
        desktop.org.tier = hello.tier;
        desktop.org.is_managed = hello.managed;
        desktop.base_ref = hello.base_ref;
        for command in [
            BridgeCommand::Usage,
            BridgeCommand::ListCommands,
            BridgeCommand::ListModels,
            BridgeCommand::ReadModes,
        ] {
            self.request(Request::Bridge(command));
        }
        self.pump();
    }

    pub(super) fn on_fact(&mut self, fact: Fact) {
        match fact {
            Fact::BridgeOpened if self.phase == Phase::Starting => {
                self.start_timer(Purpose::Ready, READY_WAIT_MS);
            }
            Fact::BridgeExited => {
                self.turn.cut_off();
                let reason = if self.phase == Phase::Starting {
                    ChatEndReason::Failed
                } else {
                    ChatEndReason::Exited
                };
                self.fall_back(reason, CardState::InTerminal { is_expired: false });
            }
            // The `claude` a relaunch ended, as asked.
            Fact::ProgramExited { .. } if self.relaunch_exited() => {}
            Fact::ProgramExited { is_failure } => {
                let reason = if is_failure {
                    self.turn.cut_off();
                    ChatEndReason::Failed
                } else {
                    ChatEndReason::Exited
                };
                self.fall_back(reason, CardState::Cancelled);
                self.request(Request::CloseBridge);
            }
            Fact::AccountStopping => {
                self.turn.cut_off();
                self.fall_back(ChatEndReason::Exited, CardState::Cancelled);
            }
            Fact::AwaitsRecords { is_waiting } => self.relaunch_awaits(is_waiting),
            Fact::Title(title) => self.title = title,
            Fact::Worktree(worktree) => self.worktree = worktree,
            Fact::StartedInWorktree {
                change,
                name,
                branch,
                base,
                default_branch,
            } => {
                if self.has_announced_worktree || self.is_ended() {
                    return;
                }
                self.has_announced_worktree = true;
                let is_created = change == WorktreeChange::Created;
                let settled = self.desktop.base_ref.map(|base| match base {
                    WorktreeBase::Fresh => DesktopWorktreeBase::Fresh,
                    WorktreeBase::Head => DesktopWorktreeBase::Head,
                });
                let body = ItemBody::Worktree {
                    change,
                    name,
                    branch,
                    base: settled.or(base).filter(|_| is_created),
                    default_branch,
                };
                self.add_entry(
                    Entry::new(new_item("worktree-start".to_owned(), body)),
                    true,
                );
            }
            Fact::BridgeOpened => {}
        }
    }

    pub(super) fn on_screen(&mut self, observation: Observation) {
        if self.is_ended() {
            return;
        }
        match observation {
            Observation::Mode(mode) => {
                self.on_observed_mode(mode);
                if mode.is_some() {
                    self.footer_back();
                }
            }
            Observation::Dialog(dialog) => self.on_dialog(dialog),
            Observation::ImageMarkers(count) => self.on_image_markers(count),
            Observation::Fast(is_fast) => self.on_fast_drawn(is_fast),
            Observation::FastRefused(sentence) => self.on_fast_refused(&sentence),
            Observation::Ultracode(outcome) => self.on_ultracode_drawn(outcome),
            Observation::Menu(prompt) => self.on_menu_drawn(prompt),
            Observation::Trust(prompt) => self.trust = prompt.filter(|_| !self.has_hello),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_only_the_cli_versions_it_was_tried_with() {
        for (version, expected) in [
            (Some("2.1.325"), true),
            (Some("2.1.400 (Claude Code)"), true),
            (Some("2.1.324"), false),
            (Some("2.2.0"), false),
            (Some("3.1.400"), false),
            (Some("x.1.400"), false),
            (None, false),
        ] {
            assert_eq!(is_supported_cli(version), expected, "{version:?}");
        }
    }
}
