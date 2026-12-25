//! Messages on their way: into a turn of their own once nothing runs, or into the turn that runs
//! when they are for its next step. One goes at a time, in the order they were written, its
//! images in Linux first. The key of the `send` goes along as the server's own name for the
//! message (`clientId`), which the history keeps: so it is known whatever became of the answer.

use std::collections::{BTreeMap, BTreeSet};

use cm_chat_proto::{ChatCommandResult, ChatImage, ItemBody, notice};
use serde_json::{Map, Value, json};

use super::emit::with_detail;
use super::lines::Ask;
use super::orders::order_in;
use super::plan::Yes;
use super::steer::Steered;
use super::timers::Purpose;
use super::{CodexConversation, Phase};
use crate::codex::rows::mark_relayed;
use crate::codex::slash::{self, Order};
use crate::codex::wire::{list, seconds, text};
use crate::codex::{CodexRequest, RELAYED_KEY, ending, in_passing, plan};
use crate::conversation::queue::{Batch, Entry, images_bytes};
use crate::translate::user_body;

/// The server takes no turn while it compacts or reviews: a message goes again after this.
const AGAIN_MS: u64 = 1_000;
/// On a busy computer it takes the server seconds to begin the turn of a message it has.
const ARRIVAL_MS: u64 = 10_000;
/// Paths of images kept that no message is known to need yet.
const KEPT_STORED: usize = 100;

/// A message on its way.
#[derive(Debug, Clone)]
pub(super) struct Outgoing {
    pub(super) entries: Vec<Entry>,
    pub(super) text: String,
    pub(super) images: Vec<ChatImage>,
    /// It waited in the queue: its row says so.
    pub(super) is_queued: bool,
    /// It goes into the turn that runs.
    pub(super) is_steer: bool,
    /// The server was given it.
    pub(super) is_sent: bool,
    /// It stands in the conversation.
    pub(super) is_read: bool,
    /// It is no message of the person's own, but what they say to a plan.
    pub(super) yes: Option<Yes>,
    /// What the server is to do for it: nobody hears it as words.
    pub(super) order: Option<Order>,
}

impl Outgoing {
    pub(super) fn alone(entry: Entry) -> Self {
        Self {
            text: entry.text.clone(),
            images: entry.images.clone(),
            order: order_in(&entry),
            entries: vec![entry],
            is_queued: false,
            is_steer: false,
            is_sent: false,
            is_read: false,
            yes: None,
        }
    }

    /// One the engine before this one gave the server.
    pub(super) fn given(entry: Entry) -> Self {
        Self {
            is_steer: true,
            is_sent: true,
            ..Self::alone(entry)
        }
    }

    fn queued(batch: Batch, is_steer: bool) -> Self {
        // It goes alone, as every command does.
        let order = match batch.entries.as_slice() {
            [only] => order_in(only),
            _ => None,
        };
        Self {
            order,
            entries: batch.entries,
            text: batch.text,
            images: batch.images,
            is_queued: true,
            is_steer,
            is_sent: false,
            is_read: false,
            yes: None,
        }
    }

    /// What the server knows it by: the key of the first `send` it is made of.
    pub(super) fn key(&self) -> &str {
        self.entries.first().map_or("", |entry| entry.key.as_str())
    }

    pub(super) fn is_persons(&self) -> bool {
        self.entries.iter().any(|entry| entry.is_person)
    }

    fn row(&self) -> ItemBody {
        said(self.key(), &self.text, self.images.clone(), self.is_queued)
    }

    pub(super) fn bytes(&self) -> usize {
        let entries: usize = self.entries.iter().map(Entry::bytes).sum();
        entries + self.text.len() + images_bytes(&self.images)
    }
}

/// The message sent under `key` as its row: of an answer what it says.
fn said(key: &str, words: &str, images: Vec<ChatImage>, is_queued: bool) -> ItemBody {
    let mut body = user_body(&in_passing::shown(words), images, is_queued);
    mark_relayed(&mut body, key);
    body
}

/// What goes with nothing else in its message: an answer is one only as long as it is alone, and
/// what the app says for another conversation is nobody's words.
fn goes_apart(entry: &Entry) -> bool {
    in_passing::is_reply(&entry.text) || entry.key.starts_with(RELAYED_KEY)
}

/// What the relay says of an image it did not store, as the person is told it ([`notice::REASON`]).
fn why_not_stored(reason: &str) -> &'static str {
    match reason {
        "media" | "content" => "format",
        "size" => "size",
        "gone" => "gone",
        _ => "storage",
    }
}

/// The words of a person's message as the server has it, its images left out.
pub(super) fn words_of(item: &Value) -> String {
    let parts = list(item, "content");
    let words: Vec<&str> = parts.iter().filter_map(|part| text(part, "text")).collect();
    slash::with_skills(parts, words.join("\n"))
}

impl CodexConversation {
    /// A turn runs, or a message is about to begin one or goes into it. What is stopped only so
    /// that something else goes is no rest either.
    pub(super) fn is_busy(&self) -> bool {
        let goes_on =
            self.is_stopping_all() && !self.queue.is_empty() && !self.queue.is_head_failed();
        self.is_turn_running()
            || self.going.is_some()
            || self.is_awaiting_arrival()
            || self.may_run_there()
            || (goes_on && !self.is_closing)
    }

    /// A turn ran, or a message was given to the server, before the connection was lost: whether
    /// that goes on is known once the conversation is open again.
    pub(super) fn may_run_there(&self) -> bool {
        let is_connecting = matches!(self.phase, Phase::Waiting | Phase::Opening);
        is_connecting && (self.last_turn.is_some() || self.not_read().next().is_some())
    }

    /// Nobody knows yet whether what the server was given begins a turn.
    pub(super) fn is_awaiting_arrival(&self) -> bool {
        self.timers.is_waiting(&Purpose::Arrival)
    }

    pub(super) fn await_arrival(&mut self) {
        self.start_timer(Purpose::Arrival, ARRIVAL_MS);
    }

    /// A turn of our own is on its way to begin.
    pub(super) fn is_opening_turn(&self) -> bool {
        self.going
            .as_ref()
            .is_some_and(|going| going.is_sent && !going.is_steer)
    }

    /// Hands over what goes next, once nothing else is on its way.
    pub(super) fn pump(&mut self) {
        let is_held_up = !self.is_open()
            || self.is_closing
            || self.is_stopping_all()
            || self.going.is_some()
            || self.is_awaiting_arrival()
            || self.timers.is_waiting(&Purpose::Again)
            || self.queue.is_head_failed()
            || self.queue.is_head_held();
        let is_steer = self.is_turn_running();
        if is_held_up || (is_steer && !self.takes_steer()) {
            return;
        }
        if let Some(batch) = self.queue.take_batch_apart(goes_apart) {
            self.begin_sending(Outgoing::queued(batch, is_steer));
        }
    }

    pub(super) fn begin_sending(&mut self, outgoing: Outgoing) {
        let mut asked = BTreeSet::new();
        for image in &outgoing.images {
            if !self.stored.contains_key(&image.id) && asked.insert(image.id.clone()) {
                self.request(CodexRequest::StoreImage {
                    image: image.clone(),
                });
            }
        }
        self.going = Some(outgoing);
        self.go_on_sending();
    }

    /// Gives it to the server once every image of it has a path there.
    fn go_on_sending(&mut self) {
        if !self.is_open() {
            return;
        }
        let Some(going) = self.going.as_ref().filter(|going| !going.is_sent) else {
            return;
        };
        if going.order.is_some() {
            self.prepare_order();
            return;
        }
        let mut input = Vec::new();
        for image in &going.images {
            let Some(path) = self.stored.get(&image.id) else {
                return;
            };
            input.push(json!({ "type": "localImage", "path": path }));
        }
        let turn = self.active_turn().map(str::to_owned);
        // A turn that runs takes no skill in: one that came since the message was typed stays in
        // its words, where the model finds its name.
        let picked = self.skills.picked(&going.text).filter(|_| turn.is_none());
        let (skill, words) = match picked {
            Some((skill, words)) => (Some(skill.part()), words),
            None => (None, going.text.as_str()),
        };
        input.extend(skill);
        if !words.is_empty() {
            input.push(json!({ "type": "text", "text": words }));
        }
        let key = going.key().to_owned();
        if self.is_turn_running() && (turn.is_none() || !going.is_steer) {
            // Somebody else's turn began meanwhile: it waits for the end of that.
            self.take_back_going(false);
            return;
        }
        let mut params = match &turn {
            Some(turn) => Map::from_iter([("expectedTurnId".to_owned(), json!(turn))]),
            None => self.next_turn_settings(),
        };
        params.insert("threadId".to_owned(), json!(self.main));
        params.insert("clientUserMessageId".to_owned(), json!(key));
        params.insert("input".to_owned(), Value::Array(input));
        if let Some(going) = &mut self.going {
            going.is_sent = true;
            going.is_steer = turn.is_some();
        }
        let method = if turn.is_some() {
            "turn/steer"
        } else {
            "turn/start"
        };
        self.ask(method, params, Ask::Send);
    }

    /// What the server is told of the turn that comes next.
    pub(super) fn next_turn_settings(&mut self) -> Map<String, Value> {
        let mut settings = self.controls.turn_settings();
        let folder = self.folder.of_turn();
        settings.extend(folder.map(|folder| ("cwd".to_owned(), json!(folder))));
        settings
    }

    pub(super) fn image_stored(&mut self, image: &str, path: &str) {
        if self.stored.len() >= KEPT_STORED {
            let waiting = self.queue.entries().iter().flat_map(|entry| &entry.images);
            let going = self.going.iter().flat_map(|going| &going.images);
            let needed: BTreeSet<&str> = waiting
                .chain(going)
                .map(|image| image.id.as_str())
                .collect();
            self.stored.retain(|id, _| needed.contains(id.as_str()));
        }
        self.stored.insert(image.to_owned(), path.to_owned());
        self.go_on_sending();
    }

    pub(super) fn image_failed(&mut self, image: &str, reason: &str) {
        let Some(going) = self.going.as_ref().filter(|going| !going.is_sent) else {
            return;
        };
        let Some(at) = going.images.iter().position(|one| one.id == image) else {
            return;
        };
        let told = BTreeMap::from([
            (notice::IMAGE.to_owned(), (at + 1).to_string()),
            (notice::IMAGES.to_owned(), going.images.len().to_string()),
            (notice::REASON.to_owned(), why_not_stored(reason).to_owned()),
        ]);
        self.send_failed(notice::IMAGE_FAILED, told);
    }

    /// It could not go: said, and it waits for the person, and what is behind it for it.
    fn send_failed(&mut self, code: &str, params: BTreeMap<String, String>) {
        if let Some(going) = self.going.take() {
            let id = self.next_item_id("notice");
            self.add_told_notice(id, code, params, None);
            self.put_back(going, true);
        }
    }

    /// `sent` did not get through: it waits again, first in the queue.
    pub(super) fn put_back(&mut self, sent: Outgoing, is_failed: bool) {
        match sent.yes {
            Some(yes) => self.yes_came_back(yes),
            None => self.queue.put_back(sent.entries, is_failed),
        }
    }

    /// The same, and it goes again only when the person says so.
    pub(super) fn hold_back(&mut self, sent: Outgoing) {
        match sent.yes {
            Some(yes) => self.yes_came_back(yes),
            None => self.queue.hold_head(sent.entries),
        }
    }

    /// The answer to `turn/start` or `turn/steer`, or to an order's request.
    pub(super) fn on_sent(&mut self, outcome: Result<&Value, &Value>) {
        let Some(going) = &self.going else { return };
        let is_steer = going.is_steer;
        match outcome {
            Ok(answer) => {
                let turn = answer.get("turn").unwrap_or(&Value::Null);
                match text(turn, "id") {
                    Some(id) if !is_steer => {
                        self.main_turn_expected(id, seconds(turn, "startedAt"));
                    }
                    None if !is_steer && self.active_turn().is_none() => {
                        self.await_arrival();
                        return;
                    }
                    _ => {}
                }
                let main = self.threads.get(&self.main);
                let has_opening = main
                    .and_then(|main| main.turn.as_ref())
                    .is_some_and(|running| running.opening.is_some());
                let taken = self.going.take().filter(|taken| !taken.is_read);
                if let Some(mut taken) = taken {
                    taken.is_steer = is_steer || has_opening;
                    self.steered.push(Steered::new(taken, self.now));
                    self.was_taken();
                }
            }
            Err(_) if is_steer => {
                // The turn takes nothing more, or is over: it goes once that is.
                self.turn.refuses_steer = self.is_turn_running();
                self.take_back_going(false);
            }
            Err(error) if ending::is_not_steerable(error) => {
                self.take_back_going(false);
                self.start_timer(Purpose::Again, AGAIN_MS);
            }
            Err(error) => self.not_taken(error),
        }
        if outcome.is_err() {
            // A stop waited for its turn.
            let main = self.main.clone();
            self.stop_goes_on(&main, Vec::new());
        }
    }

    /// The server refused what is on its way.
    pub(super) fn not_taken(&mut self, error: &Value) {
        let detail = text(error, "message").unwrap_or_default().to_owned();
        self.send_failed(notice::SUBMIT_FAILED, with_detail(&detail));
    }

    /// What is on its way waits again, first in the queue: the server did not take it.
    pub(super) fn take_back_going(&mut self, is_failed: bool) {
        if let Some(going) = self.going.take().filter(|going| !going.is_read) {
            self.put_back(going, is_failed);
        }
    }

    /// The connection was lost with a message on its way, and the history has been read since. What
    /// is not in it may be held by the turn that runs: that is seen at its end. With none running
    /// it may be about to begin its own: sent again before that is known, it would be done twice.
    pub(super) fn settle_going(&mut self) {
        let main = self.threads.get(&self.main);
        let running = main.and_then(|main| main.turn.as_ref());
        let has_begun = running.is_some_and(|running| running.active.is_some());
        let is_expected = running.is_some() && !has_begun;
        let has_opening = running.is_some_and(|running| running.opening.is_some());
        let is_unknown = |going: &Outgoing| going.is_sent && !going.is_read;
        if has_begun {
            if !has_opening {
                self.first_restored_may_open();
            }
            if let Some(mut held) = self.going.take_if(|going| is_unknown(going)) {
                held.is_steer |= has_opening;
                self.steered.push(Steered::new(held, self.now));
            }
            self.was_taken();
        }
        let is_coming = |going: &Outgoing| is_unknown(going) && !going.is_steer;
        let is_unheard = !has_begun && self.not_read().next().is_some();
        if is_expected || is_unheard || self.going.as_ref().is_some_and(is_coming) {
            self.await_arrival();
        } else {
            self.take_back_going(false);
        }
    }

    /// The turn runs that a message from before the connection was lost may have begun.
    pub(super) fn turn_has_come(&mut self) {
        if self.is_awaiting_arrival() && self.active_turn().is_some() {
            self.timers.cancel(&Purpose::Arrival);
            self.settle_going();
        }
    }

    /// Nothing more was heard of what was to begin a turn: the server was gone before it could.
    /// It goes again, or waits for the person who stopped it meanwhile.
    pub(super) fn message_was_lost(&mut self) {
        let main = self.main.clone();
        let is_stopped = self.is_stopping(&main);
        let running = self
            .threads
            .get(&main)
            .and_then(|main| main.turn.as_ref())
            .map(|running| (running.active.is_some(), running.id().to_owned()));
        match running {
            Some((true, _)) => self.settle_going(),
            Some((false, id)) if is_stopped => {
                let gone = json!({ "id": id, "status": "interrupted" });
                self.turn_is_over(&main, &gone);
            }
            Some((false, _)) => self.turn_never_began(),
            None => {
                self.take_back_unheard(is_stopped);
                self.stop_goes_on(&main, Vec::new());
            }
        }
    }

    /// Whatever the server was given and did not read waits again, in its order; `is_held`, for
    /// the person. An order always does: nobody knows whether it was carried out.
    fn take_back_unheard(&mut self, is_held: bool) {
        let steered = std::mem::take(&mut self.steered);
        let given = steered.into_iter().map(|steered| steered.sent);
        for sent in given.chain(self.going.take()).rev() {
            if sent.is_read {
                continue;
            }
            if is_held || sent.order.is_some() {
                self.hold_back(sent);
            } else {
                self.put_back(sent, false);
            }
        }
    }

    /// The row of a message of ours, by the key it was sent with: the server knows neither our
    /// images nor that it waited.
    pub(super) fn own_row(&self, item: &Value) -> Option<ItemBody> {
        if plan::is_yes(item) {
            return None;
        }
        let key = text(item, "clientId").filter(|key| !key.is_empty())?;
        let mut restored = self.steered.iter().filter(|steered| steered.is_restored);
        if let Some(first) = restored.find(|steered| steered.sent.key() == key) {
            // What went along with it is told by the server's words alone.
            return Some(said(
                key,
                &words_of(item),
                first.sent.images.clone(),
                first.sent.is_queued,
            ));
        }
        let sent = self
            .going
            .iter()
            .chain(self.steered.iter().map(|steered| &steered.sent))
            .find(|sent| sent.key() == key);
        if let Some(sent) = sent {
            return Some(sent.row());
        }
        // It went, and nobody heard so: it waits still, for all this conversation knows.
        let waiting = self.queue.entries().iter().find(|entry| entry.key == key)?;
        Some(said(key, &words_of(item), waiting.images.clone(), true))
    }

    /// The server has the message sent under `key`: it waits nowhere any more. One made of
    /// several is known by the first one's key; those behind it are told by its `words`.
    pub(super) fn server_has(&mut self, key: &str, words: &str) {
        if self.keys.result_of(key, self.now).is_none() {
            // Sent again under it, as by a page that never heard the answer, it does nothing.
            self.keys.remember(key, self.now, &ChatCommandResult::Done);
        }
        if let Some(going) = self.going.as_mut().filter(|going| going.key() == key) {
            going.is_read = true;
        }
        let mut behind = None;
        for steered in &mut self.steered {
            let is_restored = steered.is_restored;
            let sent = &mut steered.sent;
            if sent.key() == key {
                sent.is_read = true;
                behind = words.strip_prefix(sent.text.as_str());
            } else if is_restored && let Some(rest) = behind.take() {
                // It may have gone along with the one before it.
                let after = rest.strip_prefix("\n\n");
                behind = after.and_then(|rest| rest.strip_prefix(sent.text.as_str()));
                sent.is_read |= behind.is_some();
            }
        }
        let is_first = |entry: &Entry| entry.key == key;
        let Some(at) = self.queue.entries().iter().position(is_first) else {
            return;
        };
        let mut rest = words;
        while let Some(entry) = self.queue.entries().get(at) {
            let is_head = entry.key == key;
            let said = if is_head {
                Some(rest)
            } else {
                rest.strip_prefix("\n\n")
            };
            let Some(after) = said.and_then(|said| said.strip_prefix(entry.text.as_str())) else {
                if is_head {
                    // Known by its key alone.
                    self.queue.remove(key);
                }
                return;
            };
            rest = after;
            let id = entry.id.clone();
            self.queue.remove(&id);
            if rest.is_empty() {
                return;
            }
        }
    }
}
