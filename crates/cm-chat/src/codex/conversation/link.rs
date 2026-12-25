//! The way to the official server: the relay that opens and closes, the request that opens the
//! conversation there, and the facts of the processes around it.

use cm_chat_proto::{CardState, ChatEndReason, ChatEventBody, ChatRef, Timestamp, ToolState};
use serde_json::{Map, Value, json};

use super::lines::Ask;
use super::threads::Thread;
use super::timers::Purpose;
use super::{CodexConversation, Phase};
use crate::codex::wire::text;
use crate::codex::{CodexFact, CodexRefusal, CodexRequest, CodexStart, ending};

/// The relay looks for the server for ten seconds itself; one that starts its MCP servers takes
/// a while to open a conversation.
const OPEN_WAIT_MS: u64 = 120_000;
/// The relay gives up on a worktree by itself after a quarter of an hour, and says so.
const WORKTREE_WAIT_MS: u64 = 17 * 60 * 1_000;
/// How soon the server is asked once more for a conversation it says it has nothing of, or is
/// letting go of, and how often: as long as a message it was given has to begin its turn.
const ASK_AGAIN_MS: u64 = 1_000;
const MAX_REFUSALS: u8 = 10;
/// The turns a conversation that is taken up shows at once.
pub(super) const FIRST_TURNS: usize = 20;
/// Names a conversation went by, the newest last.
const KEPT_ALIASES: usize = 4;

/// The connection as it stands.
#[derive(Debug, Default)]
pub(super) struct Link {
    /// The lines of this relay read so far.
    pub(super) last_line: u64,
    /// The relay makes or opens the worktree the conversation begins in.
    pub(super) is_at_worktree: bool,
    /// The server had the conversation open once.
    pub(super) has_opened: bool,
    /// The server had it before this connection: some of it may run there.
    pub(super) is_resumed: bool,
    /// The server said as it opened it that a turn runs.
    pub(super) is_active: bool,
    /// How often the server said over this connection that it has nothing of the conversation,
    /// though the first message of it may be about to begin its turn, or that it lets go of it.
    pub(super) refusals: u8,
    /// Its history was read once: what comes with the next reading happened since.
    pub(super) has_taken_up: bool,
    /// An engine before this one heard a turn of it, or this one did before it ended.
    pub(super) has_run: bool,
    /// Requests of the server's heard before the conversation was open here, and what was heard
    /// while its history was being read.
    pub(super) held: Vec<Value>,
}

impl CodexConversation {
    pub(super) fn on_fact(&mut self, fact: CodexFact) {
        if self.is_ended() {
            if let CodexFact::Title(title) = fact {
                self.title = title;
            }
            return;
        }
        match fact {
            CodexFact::RelayOpened => {
                self.lose_link();
                self.link.last_line = 0;
                self.start_timer(Purpose::Open, OPEN_WAIT_MS);
            }
            CodexFact::RelayExited => {
                let reason = if self.link.has_opened {
                    ChatEndReason::Exited
                } else {
                    ChatEndReason::Failed
                };
                self.end(reason);
            }
            CodexFact::AccountStopping => self.end(ChatEndReason::Exited),
            CodexFact::Closing => self.close(),
            CodexFact::Title(title) => self.title = title,
            CodexFact::ImageStored { image, path } => self.image_stored(&image, &path),
            CodexFact::ImageFailed { image, reason } => self.image_failed(&image, &reason),
        }
    }

    /// The relay's own lines.
    pub(super) fn on_relay(&mut self, kind: &str, line: &Value) {
        match kind {
            "ready" => self.open_thread(),
            "closed" => self.lose_link(),
            "failed" => {
                let why = text(line, "message").or_else(|| text(line, "reason"));
                let why = why.unwrap_or_default().to_owned();
                self.refuse(match text(line, "reason") {
                    Some("worktree") => CodexRefusal::Worktree {
                        why,
                        said: text(line, "said").map(str::to_owned),
                    },
                    _ => CodexRefusal::ServerFailed(why),
                });
            }
            "worktree_opening" => {
                self.link.is_at_worktree = true;
                self.start_timer(Purpose::Open, WORKTREE_WAIT_MS);
            }
            "worktree_opened" => {
                self.link.is_at_worktree = false;
                self.start_timer(Purpose::Open, OPEN_WAIT_MS);
                self.opened_worktree(line);
            }
            "folder_gone" => self.folder.is_gone = true,
            "image_stored" => {
                if let Some((image, path)) = text(line, "id").zip(text(line, "path")) {
                    self.image_stored(image, path);
                }
            }
            "image_failed" => {
                if let Some(image) = text(line, "id") {
                    self.image_failed(image, text(line, "reason").unwrap_or_default());
                }
            }
            _ => {}
        }
    }

    /// What goes into `config` as the conversation is opened from now on, instead of what it was
    /// made with. With `is_kept` the server has it open and it is to stay as it is.
    pub fn opens_with(&mut self, settings: Map<String, Value>, is_kept: bool) {
        self.settings = settings;
        self.is_kept = is_kept;
    }

    /// Asks the server for the conversation, the settings of its start whole each time: a server
    /// that unloaded it has forgotten them.
    pub(super) fn open_thread(&mut self) {
        let is_begun = matches!(self.start, CodexStart::New | CodexStart::Fork { .. });
        let mut params = self.controls.thread_settings();
        if self.is_kept && !is_begun {
            // Given its settings once more, or others, the server would open it afresh, and end
            // the commands it left running. The next turn brings what was chosen since.
            params.retain(|name, _| name == "approvalsReviewer");
        } else {
            if !self.settings.is_empty() {
                params.insert("config".to_owned(), Value::Object(self.settings.clone()));
            }
            if let Some(instructions) = &self.instructions {
                params.insert("developerInstructions".to_owned(), json!(instructions));
            }
        }
        if let Some(folder) = self.folder.to_open(&self.start) {
            params.insert("cwd".to_owned(), json!(folder));
        }
        let first_page = json!({ "limit": FIRST_TURNS, "itemsView": "full" });
        let method = match &self.start {
            CodexStart::New => "thread/start",
            CodexStart::Resume { thread } | CodexStart::Unheard { thread } => {
                params.insert("threadId".to_owned(), json!(thread));
                params.insert("excludeTurns".to_owned(), json!(true));
                // Only this page has what is being said just now.
                params.insert("initialTurnsPage".to_owned(), first_page);
                "thread/resume"
            }
            CodexStart::Fork {
                thread,
                before_turn,
            } => {
                params.insert("threadId".to_owned(), json!(thread));
                params.insert("excludeTurns".to_owned(), json!(true));
                if let Some(turn) = before_turn {
                    params.insert("beforeTurnId".to_owned(), json!(turn));
                }
                "thread/fork"
            }
        };
        self.phase = Phase::Opening;
        self.start_timer(Purpose::Open, OPEN_WAIT_MS);
        self.ask(method, params, Ask::Open);
    }

    pub(super) fn on_opened(&mut self, outcome: Result<&Value, &Value>) {
        let answer = match outcome {
            Ok(answer) => answer,
            Err(error) if self.is_unsaved(error) => {
                self.begin_anew();
                return;
            }
            Err(error) if ending::is_letting_go(error) && self.asks_again_soon() => {
                // It forgets the settings along with it.
                self.is_kept = false;
                return;
            }
            Err(error) => {
                self.refuse(ending::refusal_of(error));
                return;
            }
        };
        let thread = answer.get("thread").unwrap_or(&Value::Null);
        let Some(id) = text(thread, "id").map(str::to_owned) else {
            self.refuse(CodexRefusal::ServerFailed(String::new()));
            return;
        };
        self.link.refusals = 0;
        let status = thread.get("status").and_then(|status| text(status, "type"));
        self.link.is_active = status == Some("active");
        let is_fork = matches!(self.start, CodexStart::Fork { .. });
        self.link.is_resumed = !matches!(self.start, CodexStart::New | CodexStart::Fork { .. });
        self.named(&id);
        self.start = CodexStart::Resume { thread: id };
        self.controls.on_opened(answer);
        self.opened_in_folder(answer);
        self.link.has_opened = true;
        match answer.get("initialTurnsPage") {
            Some(page) if self.is_in_doubt(page) => self.read_again_soon(page),
            Some(page) if !page.is_null() => self.on_page(page),
            _ if is_fork => self.ask_page(None),
            _ => self.take_up(Vec::new(), None),
        }
    }

    /// Nothing was said in the conversation, so the server kept nothing of it: another one takes
    /// its place. It says the same until the first turn has begun: a message it was given may be
    /// about to, and would be done twice.
    fn begin_anew(&mut self) {
        let is_going = self.going.as_ref().is_some_and(|going| going.is_sent);
        let is_given = is_going || self.not_read().next().is_some();
        if is_given && self.asks_again_soon() {
            return;
        }
        self.link.refusals = 0;
        self.message_was_lost();
        self.last_turn = None;
        self.start = CodexStart::New;
        self.open_thread();
    }

    /// Whether the server is asked once more: it was not asked often enough yet.
    fn asks_again_soon(&mut self) -> bool {
        let is_worth_it = self.link.refusals < MAX_REFUSALS;
        if is_worth_it {
            self.link.refusals += 1;
            self.start_timer(Purpose::AskAgain, ASK_AGAIN_MS);
        }
        is_worth_it
    }

    /// A blank conversation is only in the server's memory. It is taken for one only where nobody
    /// heard a turn of it: any other lost its history.
    fn is_unsaved(&self, error: &Value) -> bool {
        let is_gone = text(error, "message").is_some_and(|why| why.contains("no rollout found"));
        let is_unheard = matches!(self.start, CodexStart::Unheard { .. });
        is_gone && !self.has_run() && (is_unheard || self.link.has_opened)
    }

    /// Whether anybody heard a turn of the conversation begin, or read of one; one that is taken
    /// up or forked has some. Without any the next engine starts as [`CodexStart::Unheard`].
    pub fn has_run(&self) -> bool {
        self.link.has_run || self.threads.get(&self.main).is_some_and(Thread::has_run)
    }

    fn named(&mut self, thread: &str) {
        self.main = thread.to_owned();
        self.threads.of(thread).is_main = true;
        let session = thread.to_ascii_lowercase();
        if self.chat.session == session {
            return;
        }
        let name = ChatRef {
            instance: self.chat.instance,
            session,
        };
        let old = std::mem::replace(&mut self.chat, name.clone());
        self.aliases.push(old);
        if self.aliases.len() > KEPT_ALIASES {
            self.aliases.remove(0);
        }
        self.out.named = Some(name);
    }

    /// The connection is gone, or its relay is another one: what was asked over it is never
    /// answered. The conversation stands as it was heard last until the server is asked again.
    fn lose_link(&mut self) {
        self.phase = Phase::Waiting;
        self.link.held.clear();
        self.link.refusals = 0;
        self.link.is_at_worktree = false;
        self.folder.is_gone = false;
        self.asks.clear();
        self.timers.cancel(&Purpose::Open);
        self.timers.cancel(&Purpose::AskAgain);
        self.timers.cancel(&Purpose::Reread);
        self.timers.cancel(&Purpose::Arrival);
        self.timers.cancel_turn_ends();
        self.reading_over();
        self.forget_stop();
        self.fail_desktop_outcomes();
        self.threads.connection_lost();
        self.cards.connection_lost();
    }

    pub(super) fn open_timed_out(&mut self) {
        if matches!(self.phase, Phase::Waiting | Phase::Opening) {
            self.refuse(if self.link.is_at_worktree {
                CodexRefusal::Worktree {
                    why: "slow".to_owned(),
                    said: None,
                }
            } else {
                CodexRefusal::ServerFailed(String::new())
            });
        }
    }

    /// The server does not open the conversation: it is over here, with why.
    fn refuse(&mut self, why: CodexRefusal) {
        self.refusal = Some(why);
        self.end(ChatEndReason::Failed);
        self.request(CodexRequest::Close);
    }

    /// The conversation can no longer be followed: what was open is settled, and what was on its
    /// way waits again, for whoever takes the conversation up.
    pub(super) fn end(&mut self, reason: ChatEndReason) {
        if self.is_ended() {
            return;
        }
        self.close_streams();
        self.leave_plan();
        self.leave_questions();
        self.settle_open_rows(ToolState::Error, &CardState::Cancelled);
        let now = self.now;
        self.running.settle_all(now);
        self.subagents.settle_all(now);
        self.link.has_run = self.has_run();
        self.keep_handed();
        self.take_back_going(false);
        self.take_back_steered(None);
        self.turn.fell_back();
        self.threads.clear();
        self.cards.clear();
        self.stopping = None;
        self.asks.clear();
        self.link.held.clear();
        self.fail_desktop_outcomes();
        self.desktop.compacting_since = None;
        self.desktop.revision += 1;
        self.controls.turn_ended();
        self.timers.cancel_all();
        self.phase = Phase::Ended(reason);
        // The end is the log's last word: how the conversation stands comes before it.
        self.refresh();
        self.emit(ChatEventBody::Ended { reason });
    }

    /// Asks the server something; its answer comes as what `ask` is for.
    pub(super) fn ask(&mut self, method: &str, params: Map<String, Value>, ask: Ask) {
        let id = format!("{}-{}", self.request_prefix, self.next_ask);
        self.next_ask += 1;
        self.asks.insert(id.clone(), ask);
        self.send_line(json!({ "id": id, "method": method, "params": params }));
    }
}

/// What an official time says, else now.
pub(super) fn or_now(at: Option<Timestamp>, now: Timestamp) -> Timestamp {
    at.unwrap_or(now)
}
