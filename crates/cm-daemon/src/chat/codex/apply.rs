//! What one input led to: its events go to every subscriber of the conversation's log, its
//! requests are carried out, a name the server gave takes the place of the one before, and the
//! status, the desktop's panel and `conversation.json` are brought up to date.

use std::sync::Arc;
use std::time::Duration;

use cm_chat::codex::{CodexEffects, CodexFact, CodexInput, CodexRequest, CodexWaiting};
use cm_chat::conversation::HistoryBoundary;
use cm_chat_proto::notice;
use cm_model::Provider;
use cm_proto::chat::{ChatEvent, ChatEventBody, ChatRef, ConversationState, ItemBody, Timestamp};

use super::breakage::{refusal, words_of};
use super::images::store_lines;
use super::runner::CodexRunner;
use crate::chat::handle::{KeptMessages, RunnerEvent, RunnerStatus};
use crate::chat::persist::SavedConversation;
use crate::chat::runner::config::{LaunchChoice, LaunchStart, SavedMessage};

/// What is said where nobody is signed in to Codex, or no longer.
const SIGN_IN_FAILURES: [&str; 4] = [
    "api error: 401",
    "401 unauthorized",
    "not logged in",
    "sign in again",
];

impl CodexRunner {
    pub(super) async fn apply(&mut self, effects: CodexEffects) {
        let CodexEffects {
            events,
            requests,
            named,
            ..
        } = effects;
        if let Some(chat) = named {
            self.named(chat);
        }
        if !events.is_empty() {
            self.saw(&events);
            // Whoever hears of the events and reads the status at once reads what they led to.
            self.refresh_status();
            let _ = self.events.send(RunnerEvent::Events {
                chat: self.known_as.clone(),
                events: events.into(),
            });
        }
        for request in requests {
            self.perform(request).await;
        }
        self.after_input();
    }

    async fn perform(&mut self, request: CodexRequest) {
        match request {
            CodexRequest::Send(line) => self.send(&line),
            CodexRequest::StoreImage { image } => self.store_image(image.id).await,
            CodexRequest::StartTimer { id, after } => self.timers.start(id, millis(after)),
            CodexRequest::Close => self.is_close_asked = true,
        }
    }

    /// Puts an image of a message into the account's Linux, where Codex reads it.
    async fn store_image(&mut self, image: String) {
        let host = Arc::clone(&self.host);
        match self.images.read(&host, &image).await {
            Some((kind, bytes)) => {
                for line in store_lines(&image, kind, &bytes) {
                    self.relay.write(line);
                }
            }
            None => {
                tracing::warn!(host = %self.host.id, "an image to send was not kept");
                let reason = "gone".to_owned();
                self.pending
                    .push_back(CodexInput::Fact(CodexFact::ImageFailed { image, reason }));
            }
        }
    }

    /// The server named the conversation: a new one or a fork, which went by a stand-in, or one
    /// nothing was said in, which it had forgotten after a break. The same log goes on; a name
    /// the server gave before goes with those it had, by which lists tell that it is the same.
    fn named(&mut self, chat: ChatRef) {
        let was_stand_in = std::mem::replace(&mut self.is_stand_in, false);
        if chat == self.known_as {
            return;
        }
        let stand_in = std::mem::replace(&mut self.known_as, chat.clone());
        if !was_stand_in {
            self.chain.push(stand_in.clone());
        }
        tracing::info!(host = %self.host.id, "Codex named the conversation");
        self.servers
            .named(self.host.instance, &stand_in.session, &chat.session);
        self.host.rename_chat(chat.clone());
        self.desktop_shown = None;
        self.tasks_shown = None;
        self.refresh_status();
        let _ = self.events.send(RunnerEvent::Named { stand_in, chat });
    }

    /// What the runner keeps of the events themselves.
    fn saw(&mut self, events: &[ChatEvent]) {
        for event in events {
            match &event.body {
                ChatEventBody::StatusChanged { status } => {
                    let is_plan_open = status.state == ConversationState::NeedsPlanReview;
                    self.host.set_plan_open(is_plan_open);
                    self.shown_status = status.clone();
                }
                ChatEventBody::ControlsChanged { controls } => {
                    if controls.effort.is_some() {
                        self.effort.clone_from(&controls.effort);
                    }
                    if controls.mode.is_some() {
                        self.mode = controls.mode;
                    }
                    if controls.picked_model.is_some() {
                        self.picked_model.clone_from(&controls.picked_model);
                    }
                }
                ChatEventBody::ItemAdded { item } => {
                    self.has_items = true;
                    if is_sign_in_failure(&item.body) {
                        self.accounts.doubt_sign_in(self.host.instance);
                    }
                    if let ItemBody::User { text, .. } = &item.body
                        && self.title.first_words.is_none()
                    {
                        self.title.first_words = Some(text.clone());
                        self.retitle();
                    }
                }
                ChatEventBody::Ended { reason } => {
                    self.ended = Some(*reason);
                    self.leaves_running = self.may_run_on();
                    // Whoever hears of the end finds the reason with the host.
                    if self.refused.is_none()
                        && let Some(why) = self.conversation.refusal()
                    {
                        let error = self.naming_server(refusal(why));
                        tracing::warn!(host = %self.host.id, code = %error.code, "Codex did not open the conversation");
                        self.doubt(error.code);
                        self.refuse(error);
                    }
                }
                _ => {}
            }
        }
    }

    pub(super) fn after_input(&mut self) {
        self.tell_switch();
        let shown = (self.conversation.desktop_revision(), self.lacks_tools);
        if self.desktop_shown != Some(shown) {
            self.desktop_shown = Some(shown);
            let _ = self.events.send(RunnerEvent::DesktopChanged);
        }
        self.refresh_status();
        self.refresh_saved();
    }

    /// Whoever asked for a switch hears what came of it: it is in force from the next turn on,
    /// or waits for the turn that runs.
    fn tell_switch(&mut self) {
        if self.switch_waiters.is_empty() {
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
            // Told once is enough.
            let _ = self.conversation.take_failed_switch();
        }
    }

    /// The server has yet to tell the conversation's past, and there is nothing else to show: all
    /// of it is older than what memory holds, and where it goes on is not known either.
    fn awaits_past(&self) -> bool {
        !self.has_items
            && self.conversation.older_cursor().is_none()
            && self.conversation.history_boundary() == HistoryBoundary::Latest
    }

    pub(super) fn refresh_status(&mut self) {
        // Both change only with the desktop's revision: most inputs (streamed text) leave them.
        let revision = self.conversation.desktop_revision();
        let of_desktop = (self.tasks_shown != Some(revision)).then(|| {
            self.tasks_shown = Some(revision);
            let compacting_since = self.conversation.chat_desktop().compacting_since;
            (
                self.conversation.running_tasks(),
                compacting_since.is_some(),
            )
        });
        let status = RunnerStatus {
            host: self.host.id.clone(),
            // A window that waits for the link finds the past there.
            is_linked: self.is_linked && !self.awaits_past(),
            stuck: None,
            last_words: self.conversation.refusal().and_then(words_of),
            is_compacting: match &of_desktop {
                Some((_, is_compacting)) => *is_compacting,
                None => self.status.borrow().is_compacting,
            },
            is_cleared: false,
            chat: self.known_as.clone(),
            chain: self.chain.clone(),
            epoch: self.conversation.log().epoch().to_owned(),
            status: self.shown_status.clone(),
            but_for_own_card: self.conversation.state_but_for_own_card(),
            title: self.conversation.title().to_owned(),
            cwd: self.host.cwd.clone(),
            worktree: self.worktree(),
            parent: self.config.parent.clone(),
            origin: self.config.start.origin().map(str::to_owned),
            is_resumed: self.config.start.is_resumed(),
            // A rebuilt or continued conversation's first events go out before its unseen end
            // is handed back: it never shows seen meanwhile, which would make it end anew.
            is_unseen: self.conversation.has_unseen_end() || self.config.is_unseen,
            ended: self.ended,
            running: self.runs_on(),
            refused: self.refused,
            kept: self.kept(),
            tasks: Vec::new(),
            updated_at: Timestamp::now(),
        };
        let tasks = of_desktop.map(|(tasks, _)| tasks);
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

    /// What it runs on now, for a rebuild and for whoever takes it up again.
    pub(super) fn runs_on(&self) -> LaunchChoice {
        LaunchChoice {
            provider: Provider::Codex,
            mode: self.mode,
            model: self.picked_model.clone(),
            effort: self.effort.clone(),
            tier: self.conversation.chosen_tier().map(str::to_owned),
            ..LaunchChoice::default()
        }
    }

    fn kept(&self) -> Option<KeptMessages> {
        let limit = self.conversation.usage_limit()?;
        Some(KeptMessages {
            window: limit.window.clone(),
            resets_at: limit.resets_at,
            count: u32::try_from(self.conversation.waiting().len()).unwrap_or(u32::MAX),
        })
    }

    fn refresh_saved(&mut self) {
        let waiting = self.conversation.waiting();
        let host = Arc::clone(&self.host);
        self.images
            .keep_only(&host, &self.conversation.images_held());
        let mut saved = SavedConversation::new(&self.config);
        // A fork the server has not named has no name to keep; a new one goes by its stand-in.
        let is_unnamed_fork =
            self.is_stand_in && matches!(self.config.start, LaunchStart::Fork { .. });
        let now = (!is_unnamed_fork).then_some(&self.known_as);
        saved.chats = self
            .chain
            .iter()
            .chain(now)
            .map(|chat| chat.session.clone())
            .collect();
        // Ahead of what a restart kept and the engine does not have back yet.
        let saved_message = |CodexWaiting { message, is_handed }| SavedMessage {
            images: self.images.saved(&message.images),
            key: message.key,
            text: message.text,
            is_held: message.is_held,
            is_handed,
        };
        saved
            .queue
            .splice(..0, waiting.into_iter().map(saved_message));
        if let Some(limit) = self.conversation.usage_limit() {
            saved.limit = Some(limit.clone());
        }
        if let Some(turn) = self.conversation.running_turn() {
            saved.running_turn = Some(turn.to_owned());
        }
        if let Some(switch) = self.conversation.unmet_switch()
            && switch.is_open()
        {
            saved.switch = Some(switch.clone());
        }
        let withdrawn = self.conversation.withdrawn(Timestamp::now());
        saved.withdrawn.extend(withdrawn);
        // From its first turn on the server keeps it on disk, and a fork from the start.
        let is_kept = self.conversation.has_run() && !self.is_stand_in;
        saved.resume = is_kept.then(|| self.known_as.session.clone());
        saved.last = (self.mode.is_some() || self.picked_model.is_some()).then(|| self.runs_on());
        saved.is_unseen = self.status.borrow().is_unseen;
        saved.title = self.conversation.title().to_owned();
        saved.ended_by = self.ended;
        saved.is_blank = matches!(self.config.start, LaunchStart::New { .. })
            && saved.resume.is_none()
            && self.title.first_words.is_none()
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

/// Whether a turn failed, or was never taken, for the sign-in: the engine tells the first in the
/// words the app knows from Claude Code, the second in the official server's.
fn is_sign_in_failure(body: &ItemBody) -> bool {
    let ItemBody::Notice { code, params } = body else {
        return false;
    };
    let is_failure = matches!(code.as_str(), notice::TURN_ERROR | notice::SUBMIT_FAILED);
    let said = params.get(notice::DETAIL).map(|said| said.to_lowercase());
    is_failure && said.is_some_and(|said| SIGN_IN_FAILURES.iter().any(|words| said.contains(words)))
}

fn millis(after: Duration) -> u64 {
    u64::try_from(after.as_millis()).unwrap_or(u64::MAX)
}
