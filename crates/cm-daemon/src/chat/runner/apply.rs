//! What one input led to: its events go to every subscriber of the conversation's log, its
//! requests are carried out, a `/clear`'s successor takes over, and whatever the status, the
//! desktop's panel, the screen's interest and `conversation.json` derive from is brought up to
//! date.

use std::collections::BTreeMap;
use std::sync::Arc;

use cm_chat::conversation::{Conversation, Effects};
use cm_chat_proto::notice;
use cm_chat_screen::image_marker;
use cm_proto::chat::{ChatEvent, ChatEventBody, ItemBody, Timestamp};

use super::config::{LaunchChoice, LaunchStart, SavedMessage};
use super::ended::EndedChat;
use super::{Runner, std_now};
use crate::chat::follow::holds_resizes;
use crate::chat::handle::{KeptMessages, RunnerEvent, RunnerStatus};
use crate::chat::persist::SavedConversation;

impl Runner {
    pub(crate) async fn apply(&mut self, effects: Effects) {
        let Effects {
            events,
            requests,
            successor,
            ..
        } = effects;
        self.note_named();
        if !events.is_empty() {
            self.saw(&events);
            // Whoever hears of the events and reads the status at once reads what they led to.
            self.refresh_status();
            let chat = self.conversation.chat().clone();
            let _ = self.events.send(RunnerEvent::Events {
                chat,
                events: events.into(),
            });
        }
        for request in requests {
            self.perform(request).await;
        }
        if let Some(successor) = successor {
            self.succeed(*successor);
        }
        let host = Arc::clone(&self.host);
        self.images
            .keep_only(&host, &self.conversation.images_held());
        self.after_input();
    }

    /// What the runner keeps of the events themselves.
    fn saw(&mut self, events: &[ChatEvent]) {
        for event in events {
            match &event.body {
                ChatEventBody::StatusChanged { status } => self.shown_status = status.clone(),
                ChatEventBody::ControlsChanged { controls } => {
                    self.is_switching = controls.switching.is_some();
                    if controls.effort.is_some() {
                        self.effort.clone_from(&controls.effort);
                    }
                    if controls.mode.is_some() {
                        self.mode = controls.mode;
                    }
                    if let Some(model) = self.conversation.picked_model() {
                        self.picked_model = Some(model.to_owned());
                    }
                }
                ChatEventBody::ItemAdded { item } => {
                    if let ItemBody::Notice { code, params } = &item.body {
                        self.log_unsent(code, params);
                    }
                    if let ItemBody::User { text, .. } = &item.body
                        && self.first_words.is_none()
                    {
                        self.first_words = Some(text.clone());
                        self.retitle();
                    }
                }
                ChatEventBody::Ended { reason } => self.ended = Some(*reason),
                _ => {}
            }
        }
    }

    /// A message the terminal's box did not take, with what its screen shows of pictures: none
    /// when it cannot be read. Nothing of the message goes into the log.
    fn log_unsent(&self, code: &str, params: &BTreeMap<String, String>) {
        if code != notice::IMAGE_FAILED && code != notice::SUBMIT_BLOCKED {
            return;
        }
        let markers = self
            .screen
            .read_tail(image_marker::TAIL_ROWS, image_marker::is_fresh_enough)
            .map(|tail| image_marker::attached_images(&tail));
        tracing::warn!(
            host = %self.host.id,
            code,
            detail = params.get(notice::DETAIL).map(String::as_str),
            ?markers,
            untrusted_reads = self.screen.untrusted_reads(),
            rebuilds = self.screen.rebuilds,
            "a message did not go into the terminal"
        );
    }

    /// A fork's plugin named its own session (or its first turn did): the same conversation and
    /// log go on under it, and the stand-in is forgotten. Which session has a file of its own is
    /// still for the turns to say: a fork has none until something was said in it.
    fn note_named(&mut self) {
        let is_named = self
            .stand_in
            .as_ref()
            .is_some_and(|stand_in| stand_in != self.conversation.chat());
        if !is_named {
            return;
        }
        let Some(stand_in) = self.stand_in.take() else {
            return;
        };
        let chat = self.conversation.chat().clone();
        tracing::info!(host = %self.host.id, "a fork took its own session");
        self.host.rename_chat(chat.clone());
        self.desktop_shown = None;
        self.tasks_shown = None;
        self.refresh_status();
        let _ = self.events.send(RunnerEvent::Named { stand_in, chat });
    }

    /// `/clear`, or `hello` naming another session: the same `claude` goes on as another
    /// conversation; this one ends, readable.
    fn succeed(&mut self, successor: Conversation) {
        let previous = std::mem::replace(&mut self.conversation, successor);
        let next = self.conversation.chat().clone();
        tracing::info!(host = %self.host.id, "a chat went on as a new conversation");
        // A `claude` was started for it alone (`start_cleared`): so it starts from now on.
        if matches!(&self.taken, LaunchStart::New { session } if *session == next.session) {
            self.config.start = self.taken.clone();
        }
        self.chain.push(previous.chat().clone());
        self.host.rename_chat(next.clone());
        self.desktop_shown = None;
        self.tasks_shown = None;
        self.shown_status = self.conversation.snapshot().status;
        self.first_words = None;
        self.cli_title = None;
        let previous = Arc::new(EndedChat::new(previous));
        self.refresh_status();
        let _ = self.events.send(RunnerEvent::Succeeded { previous, next });
    }

    pub(crate) fn after_input(&mut self) {
        let interest = self.conversation.screen_interest();
        self.screen.set_interest(std_now(), interest);
        self.host
            .tap
            .hold_resizes(holds_resizes(self.is_switching, interest));
        self.tell_switch();
        self.refresh_desktop();
        self.refresh_status();
        self.refresh_saved();
    }

    /// Whoever asked for a switch hears what came of it, or that it has to wait.
    fn tell_switch(&mut self) {
        if self.switch_waiters.is_empty() || self.conversation.is_switch_under_way() {
            return;
        }
        let Some(report) = self.conversation.switch_report().cloned() else {
            return;
        };
        let waiters = std::mem::take(&mut self.switch_waiters);
        let told = waiters
            .into_iter()
            .filter_map(|waiter| waiter.send(report.clone()).ok())
            .count();
        if told > 0 && !report.is_open() {
            self.conversation.note_switch_told();
        }
    }

    fn refresh_desktop(&mut self) {
        let revision = self.conversation.desktop_revision();
        let shown = (revision, self.engine_use.is_without_tools());
        if self.desktop_shown != Some(shown) {
            self.desktop_shown = Some(shown);
            let _ = self.events.send(RunnerEvent::DesktopChanged);
        }
    }

    pub(super) fn refresh_status(&mut self) {
        // Tasks change only with the desktop's revision: most inputs (streamed text) leave them.
        let revision = self.conversation.desktop_revision();
        let tasks = (self.tasks_shown != Some(revision)).then(|| {
            self.tasks_shown = Some(revision);
            self.conversation.running_tasks()
        });
        let chat = self.conversation.chat().clone();
        let ended = self.ended;
        let status = RunnerStatus {
            host: self.host.id.clone(),
            is_linked: self.conversation.has_hello(),
            stuck: self.lead_start.as_ref().and_then(|start| start.stuck),
            last_words: self.last_words.clone(),
            is_compacting: self.conversation.is_compacting(),
            is_cleared: self.conversation.is_cleared(),
            chat,
            chain: self.chain.clone(),
            epoch: self.conversation.log().epoch().to_owned(),
            status: self.shown_status.clone(),
            but_for_own_card: self.conversation.state_but_for_own_card(),
            title: self.conversation.title().to_owned(),
            cwd: self.host.cwd.clone(),
            worktree: self.worktree.name(),
            parent: self.config.parent.clone(),
            origin: self.taken.origin().map(str::to_owned),
            is_resumed: self.taken.is_resumed(),
            // A rebuilt or continued conversation's first events go out before its unseen end
            // is handed back: it never shows seen meanwhile, which would make it end anew.
            is_unseen: self.conversation.has_unseen_end() || self.config.is_unseen,
            ended,
            running: super::config::LaunchChoice {
                provider: self.config.launch.provider,
                mode: self.mode,
                model: self.picked_model.clone(),
                effort: self.effort.clone(),
                tier: None,
                worktree: None,
                engine: self.config.launch.engine,
                last_engine: self.config.launch.last_engine,
                plugin: self.config.launch.plugin.clone(),
            },
            refused: self.refused,
            kept: KeptMessages::of(&self.conversation),
            tasks: Vec::new(),
            updated_at: Timestamp::now(),
        };
        self.status.send_if_modified(|shown| {
            let was = std::mem::take(&mut shown.tasks);
            let is_listed_same = RunnerStatus {
                updated_at: shown.updated_at,
                ..status.clone()
            } == *shown;
            let are_tasks_changed = tasks.as_ref().is_some_and(|tasks| *tasks != was);
            let tasks = tasks.unwrap_or(was);
            if !is_listed_same {
                *shown = RunnerStatus { tasks, ..status };
                return true;
            }
            shown.tasks = tasks;
            are_tasks_changed
        });
    }

    fn refresh_saved(&mut self) {
        let mut saved = SavedConversation::new(&self.config);
        // A fork not yet named has no session of its own to keep.
        let now = self.stand_in.is_none().then(|| self.conversation.chat());
        saved.chats = self
            .chain
            .iter()
            .chain(now)
            .map(|chat| chat.session.clone())
            .collect();
        // Ahead of what a restart kept and the engine does not have back yet.
        let waiting = self
            .conversation
            .waiting()
            .into_iter()
            .map(|waiting| SavedMessage {
                key: waiting.key,
                text: waiting.text,
                images: self.images.saved(&waiting.images),
                is_held: waiting.is_held,
                is_handed: false,
            });
        saved.queue.splice(..0, waiting);
        if let Some(limit) = self.conversation.usage_limit() {
            saved.limit = Some(limit.clone());
        }
        // Until the engine has back what a restart kept.
        if let Some(switch) = self.conversation.switch_to_keep() {
            saved.switch = Some(switch.clone());
        }
        let withdrawn = self.conversation.withdrawn(Timestamp::now());
        saved.withdrawn.extend(withdrawn);
        saved.resume.clone_from(&self.own_session);
        let last = LaunchChoice {
            provider: self.config.launch.provider,
            mode: self.mode,
            model: self.picked_model.clone(),
            effort: self.effort.clone(),
            tier: None,
            worktree: None,
            engine: None,
            last_engine: None,
            plugin: None,
        };
        saved.last = (last.mode.is_some() || last.model.is_some()).then_some(last);
        saved.is_unseen = self.status.borrow().is_unseen;
        // One its window ended, or that went on in Claude Desktop, stopped as the person wanted.
        saved.is_turn_unfinished = !self.host.is_closed()
            && (saved.is_turn_unfinished || self.conversation.is_turn_unfinished());
        saved.title = self.conversation.title().to_owned();
        saved.ended_by = self.status.borrow().ended;
        saved.is_blank = matches!(self.config.start, LaunchStart::New { .. })
            && self.own_session.is_none()
            && self.first_words.is_none()
            && self.chain.len() == self.config.chain.len()
            && saved.queue.is_empty();
        let is_same = self.persisted.as_ref().is_some_and(|persisted| {
            SavedConversation {
                updated_at: persisted.updated_at,
                ..saved.clone()
            } == *persisted
        });
        if !is_same {
            self.persisted = Some(saved.clone());
            self.persister.save(saved);
        }
    }
}
