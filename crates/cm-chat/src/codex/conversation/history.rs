//! The server's own history of the conversation: its newest turns are read whenever it is taken
//! up, by a new daemon or over a new connection, and merged with what was heard before, so that
//! nothing is missing and nothing shows twice.

use std::collections::BTreeSet;

use cm_chat_proto::{CardState, ItemBody, ToolState, TurnEndReason, notice};
use serde_json::{Map, Value, json};

use super::lines::Ask;
use super::link::FIRST_TURNS;
use super::mend::Mending;
use super::rows::{Drawn, is_unsettled};
use super::send::words_of;
use super::threads::Thread;
use super::timers::Purpose;
use super::{CodexConversation, Phase};
use crate::codex::CodexStart;
use crate::codex::ending::{self, is_unended};
use crate::codex::in_passing::Asked;
use crate::codex::notices::is_mark;
use crate::codex::past::{self, PastTurn};
use crate::codex::rows::{Row, row_id};
use crate::codex::subagents::Of;
use crate::codex::wire::{list, millis, seconds, text};
use crate::conversation::HistoryBoundary;
use crate::conversation::turn::millis_between;

/// Pages read on for turns missed while the connection was gone.
const MAX_PAGES: u8 = 10;
/// A turn that ended so shortly before may be told wrong.
const JUST_ENDED_MS: u64 = 10_000;
/// After this the history has it right; for a turn that has yet to begin, each time after twice
/// as long.
const REREAD_MS: u64 = 200;
/// Six times are as long as a message has to begin its turn.
const MAX_DOUBTS: u32 = 6;

/// Pages of the history being read, the newest turn first.
#[derive(Debug, Default)]
pub(super) struct Reading {
    turns: Vec<Value>,
    pages: u8,
    /// Where the page asked for last begins.
    cursor: Option<String>,
    /// How often its newest turn was told as nobody could believe it, and that page.
    doubts: u32,
    doubted: Option<Value>,
    pub(super) mending: Option<Mending>,
}

impl Reading {
    /// What came of it so far, cut or in doubt as it may be: turns, the newest first, and where
    /// older ones go on.
    fn so_far(self) -> (Vec<Value>, Option<String>) {
        let page = self.mending.map(|mending| mending.page);
        let mut turns = self.turns;
        let Some(page) = page.or(self.doubted) else {
            return (turns, self.cursor);
        };
        turns.extend(list(&page, "data").iter().cloned());
        (turns, text(&page, "nextCursor").map(str::to_owned))
    }
}

impl CodexConversation {
    pub(super) fn is_reading(&self) -> bool {
        self.reading.is_some()
    }

    pub(super) fn reading_over(&mut self) {
        self.reading = None;
    }

    /// A conversation taken up at the very moment its turn ends may have that turn told as
    /// interrupted though it went through, and nothing corrects it later.
    pub(super) fn is_in_doubt(&self, page: &Value) -> bool {
        let Some(newest) = list(page, "data").first() else {
            return false;
        };
        let ended = seconds(newest, "completedAt");
        text(newest, "status") == Some("interrupted")
            && ended.is_none_or(|ended| millis_between(ended, self.now) < JUST_ENDED_MS)
    }

    /// The turn has yet to begin: the server says that the conversation is at work.
    fn is_about_to_begin(&self, page: &Value) -> bool {
        let is_reread = self.reading.as_ref().is_some_and(|reading| {
            reading.cursor.is_none() && (1..MAX_DOUBTS).contains(&reading.doubts)
        });
        let newest = list(page, "data").first();
        is_reread && self.link.is_active && newest.is_some_and(is_unended)
    }

    /// Whatever happens until then waits its turn.
    pub(super) fn read_again_soon(&mut self, page: &Value) {
        let reading = self.reading.get_or_insert_default();
        let after = REREAD_MS << reading.doubts;
        reading.doubts += 1;
        reading.doubted = Some(page.clone());
        self.start_timer(Purpose::Reread, after);
    }

    /// The conversation ends, or the server tells no more of its history: what came of that so far
    /// says what runs.
    pub(super) fn read_no_further(&mut self) {
        let Some(reading) = self.reading.take() else {
            return;
        };
        self.timers.cancel(&Purpose::Reread);
        let (mut turns, older) = reading.so_far();
        let is_unread = self.is_past_unread() && turns.is_empty();
        let is_coming = self.link.is_active && turns.first().is_some_and(is_unended);
        if is_coming {
            turns.remove(0);
        }
        self.take_up_newest_first(turns, older);
        if is_unread {
            // The next connection may tell it.
            self.link.has_taken_up = false;
        }
        if is_coming && self.active_turn().is_none() {
            self.await_arrival();
        }
    }

    pub(super) fn ask_page(&mut self, cursor: Option<&str>) {
        self.reading.get_or_insert_default().cursor = cursor.map(str::to_owned);
        self.ask_turns(FIRST_TURNS, cursor, Ask::Page);
    }

    pub(super) fn ask_turns(&mut self, limit: usize, cursor: Option<&str>, ask: Ask) {
        let mut params = Map::new();
        params.insert("threadId".to_owned(), json!(self.main));
        params.insert("limit".to_owned(), json!(limit));
        params.insert("itemsView".to_owned(), json!("full"));
        if let Some(cursor) = cursor {
            params.insert("cursor".to_owned(), json!(cursor));
        }
        self.ask("thread/turns/list", params, ask);
    }

    pub(super) fn on_page_answer(&mut self, outcome: Result<&Value, &Value>) {
        if !self.is_reading() {
            // Nobody waits for it any more.
            return;
        }
        match outcome {
            Ok(page) if self.is_about_to_begin(page) => self.read_again_soon(page),
            Ok(page) => self.on_page(page),
            Err(_) => {
                self.read_no_further();
                self.add_notice(notice::HISTORY_FAILED, "");
            }
        }
    }

    /// One page: the newest turns, or those before the page read last.
    pub(super) fn on_page(&mut self, page: &Value) {
        let cursor = self.reading.as_mut().and_then(|read| {
            read.doubted = None;
            read.cursor.clone()
        });
        if !self.mends(page, cursor) {
            self.on_whole_page(page);
        }
    }

    /// While none of the turns read was heard of before, some between them and what is known are
    /// still missing.
    pub(super) fn on_whole_page(&mut self, page: &Value) {
        let mut reading = self.reading.take().unwrap_or_default();
        reading.pages += 1;
        reading.turns.extend(list(page, "data").iter().cloned());
        let next = text(page, "nextCursor").map(str::to_owned);
        let known = self.threads.get(&self.main);
        let is_known = |turn: &Value| {
            let id = text(turn, "id").unwrap_or_default();
            known.is_some_and(|thread| thread.has_ended(id) || thread.is_running(id))
        };
        let has_gap = known.is_some_and(Thread::has_run) && !reading.turns.iter().any(is_known);
        if has_gap
            && reading.pages < MAX_PAGES
            && let Some(cursor) = &next
        {
            self.reading = Some(reading);
            self.ask_page(Some(cursor));
            return;
        }
        // Read to its beginning, it has no gap: what was known of it was taken back since.
        let is_whole = next.is_none();
        self.take_up_newest_first(reading.turns, next);
        if has_gap && !is_whole {
            self.add_notice(notice::EVENTS_LOST, "");
        }
    }

    fn take_up_newest_first(&mut self, mut turns: Vec<Value>, older: Option<String>) {
        turns.reverse();
        self.take_up(turns, older);
    }

    /// The conversation is open, with `turns` of its history, oldest first.
    pub(super) fn take_up(&mut self, turns: Vec<Value>, older: Option<String>) {
        let turns = past::settled(&turns);
        self.timers.cancel(&Purpose::Open);
        self.reading = None;
        self.phase = Phase::Open;
        let pasts = past::turns_of(&turns);
        let open_plan = pasts.iter().find_map(|past| past.open_plan.clone());
        let asked: Vec<Asked> = pasts.iter().flat_map(|past| past.asked.clone()).collect();
        let known = self.threads.of(&self.main);
        let ended_here = |past: &PastTurn| past.ids.iter().any(|id| known.has_ended(id));
        let first_known = pasts.iter().position(ended_here);
        // What is older than that is no news: the history gives it.
        let older_ones = &pasts[..first_known.unwrap_or(0)];
        for id in older_ones.iter().flat_map(|past| &past.ids) {
            known.note_ended(id);
        }
        let is_first = !self.link.has_taken_up && first_known.is_none();
        if is_first {
            // Later on the conversation goes back further than what is read again.
            self.older = older;
            self.link.has_taken_up = true;
        }
        let unsettled: Vec<String> = self
            .items
            .iter()
            .filter(|entry| is_unsettled(&entry.item.body))
            .map(|entry| entry.item.id.clone())
            .collect();
        self.close_streams();
        let mut seen = BTreeSet::new();
        for past in pasts {
            let official: Vec<&Value> = turns
                .iter()
                .filter(|turn| {
                    text(turn, "id").is_some_and(|id| past.ids.iter().any(|of| of == id))
                })
                .collect();
            seen.extend(past.rows.iter().map(|row| row.id.clone()));
            self.merge_turn(past, &official, is_first);
        }
        self.settle_rows(
            unsettled.into_iter().filter(|id| !seen.contains(id)),
            ToolState::Error,
            &CardState::Cancelled,
        );
        self.turn_left_out(&turns);
        if !turns.is_empty() {
            self.follow_plan(open_plan);
            self.follow_questions(asked);
        }
        self.tell_left_worktree();
        self.settle_going();
        self.follow_held();
        self.await_asked_again();
        self.find_skills();
        if self.link.is_resumed {
            let main = self.main.clone();
            self.find_still_running(&main);
            self.find_subagents();
        }
        self.go_on_stopping();
    }

    /// One turn of the history, `official` as the server has it: a review's in two halves.
    fn merge_turn(&mut self, mut past: PastTurn, official: &[&Value], is_first: bool) {
        let main = self.main.clone();
        let mut said = official.iter().flat_map(|half| list(half, "items"));
        let holds_restored =
            said.any(|item| text(item, "clientId").is_some_and(|key| self.is_restored(key)));
        for turn in official {
            let id = text(turn, "id").unwrap_or_default();
            for item in list(turn, "items") {
                self.note_taken(id, item, &mut past.rows);
            }
        }
        let has_rows = !past.rows.iter().all(|row| is_mark(&row.body));
        let turn = past.ids.first().map_or("", String::as_str);
        for item in official.iter().flat_map(|half| list(half, "items")) {
            self.keep_whole(turn, item, &mut past.rows);
            let is_news = self
                .subagents
                .started_before(Of { agent: None, turn }, item);
            self.desktop.revision += u64::from(is_news);
        }
        let known = self.threads.of(&main);
        let is_over_here = past.ids.iter().any(|id| known.has_ended(id));
        let was_running = past.ids.iter().any(|id| known.is_running(id));
        if past.is_running {
            if !is_over_here {
                self.go_on_with(past, official);
            }
            return;
        }
        let drawn = match (is_over_here, is_first) {
            (true, _) => Drawn::IfKnown,
            (false, true) => Drawn::Past,
            (false, false) => Drawn::Now,
        };
        let first = past.ids.first().map_or("", String::as_str);
        let is_first_half = |turn: &&&Value| text(turn, "id") == Some(first);
        let whole = official.iter().find(is_first_half).or(official.last());
        let whole = whole.copied().unwrap_or(&Value::Null);
        // The engine before this one had it running, or had given the server the message in it:
        // only that it went to its end is news.
        let is_last = |id: &String| self.last_turn.as_ref() == Some(id);
        let is_last = past.ids.iter().any(is_last);
        let is_news = is_first
            && (is_last || holds_restored)
            && ending::reason_of(whole) != TurnEndReason::Stopped;
        for row in past.rows {
            let is_end = matches!(row.body, ItemBody::TurnEnd { .. } | ItemBody::Notice { .. });
            let is_told_now = is_news && is_end;
            self.draw(row, if is_told_now { Drawn::Now } else { drawn });
        }
        self.note_background(first, official);
        if is_over_here {
            return;
        }
        let mut ending = Vec::new();
        if was_running {
            ending = self.ended_by_stop(&main);
            self.threads.of(&main).end();
            for id in &past.ids {
                self.running.turn_over(id, &ending);
            }
        }
        for id in &past.ids {
            self.threads.of(&main).note_ended(id);
        }
        if was_running || is_news || !is_first {
            self.turn_ended_unheard(whole, has_rows, ending);
        } else if is_last {
            self.last_turn = None;
        }
    }

    /// The turn that runs: its rows, and what is still open of it. What of it is heard from now on
    /// comes under the first of its ids.
    fn go_on_with(&mut self, past: PastTurn, official: &[&Value]) {
        let started_at = official.iter().find_map(|turn| seconds(turn, "startedAt"));
        // Only what is sent through this app has a key.
        let mut items = official.iter().flat_map(|half| list(half, "items"));
        let is_ours = items.any(|item| text(item, "clientId").is_some());
        for id in &past.ids {
            self.main_turn_begins(id, started_at, is_ours);
        }
        for row in past.rows {
            self.put_row(row);
        }
        let main = self.main.clone();
        let turn = past.ids.first().map_or("", String::as_str);
        for half in official {
            self.threads.of(&main).reread(turn, list(half, "items"));
        }
        for item in official.iter().flat_map(|half| list(half, "items")) {
            self.note_subagent(&main, turn, item, false);
            let kind = text(item, "type").unwrap_or_default();
            let is_open = millis(item, "completedAtMs").is_none();
            if is_open || matches!(kind, "userMessage" | "enteredReviewMode") {
                self.item_begins(kind, item);
            }
            if is_open {
                self.resume_item(turn, item);
            } else {
                self.note_plan(turn, item);
            }
        }
        for half in official {
            self.note_commands(&main, turn, list(half, "items"));
        }
    }

    /// Commands of a turn that runs.
    pub(super) fn note_commands(&mut self, thread: &str, turn: &str, items: &[Value]) {
        for item in items {
            let is_command = text(item, "type") == Some("commandExecution");
            if is_command && text(item, "status") == Some("inProgress") {
                self.running.started(thread, turn, item);
            }
        }
    }

    /// Commands of a turn that is over which the history says still run.
    fn note_background(&mut self, turn: &str, official: &[&Value]) {
        let main = self.main.clone();
        let mut has_any = false;
        for item in official.iter().flat_map(|half| list(half, "items")) {
            if text(item, "type") != Some("commandExecution") {
                continue;
            }
            if text(item, "status") == Some("inProgress") {
                self.running.started(&main, turn, item);
                has_any = true;
            } else {
                has_any |= self.running.ended(turn, item, self.now);
            }
        }
        if has_any {
            self.running.turn_over(turn, &[]);
            self.desktop.revision += 1;
        }
    }

    /// The history leaves out the commands that go on after their turn, and may still call one
    /// running whose service was killed under it: the server's own list has just those that run.
    pub(super) fn find_still_running(&mut self, thread: &str) {
        let params = Map::from_iter([("threadId".to_owned(), json!(thread))]);
        self.ask(
            "thread/backgroundTerminals/list",
            params,
            Ask::StillRunning(thread.to_owned()),
        );
    }

    pub(super) fn on_still_running(&mut self, thread: &str, outcome: Result<&Value, &Value>) {
        let Ok(answer) = outcome else { return };
        let listed = list(answer, "data");
        for one in listed {
            if self.running.found(thread, one, self.now) {
                self.desktop.revision += 1;
            }
        }
        if text(answer, "nextCursor").is_some() {
            return;
        }
        let runs: BTreeSet<&str> = listed
            .iter()
            .filter_map(|one| text(one, "itemId"))
            .collect();
        let gone: Vec<(String, String)> = self
            .running
            .tasks()
            .iter()
            .filter_map(|task| self.running.place_of(&task.id))
            .filter(|place| place.thread == thread && !runs.contains(place.item.as_str()))
            .map(|place| (place.turn.clone(), place.item.clone()))
            .collect();
        for (turn, item) in gone {
            self.command_is_gone(&turn, &item);
        }
    }

    /// The server runs a command no longer, and its end was not heard.
    pub(super) fn command_is_gone(&mut self, turn: &str, item: &str) {
        let ended = json!({
            "type": "commandExecution",
            "id": item,
            "status": "failed",
            "exitCode": -1,
        });
        if self.running.ended(turn, &ended, self.now) {
            self.desktop.revision += 1;
        }
    }

    /// A message of ours that the server has: its key was taken, whatever was heard of it, and
    /// its row shows it as it was sent.
    fn note_taken(&mut self, turn: &str, item: &Value, rows: &mut [Row]) {
        if text(item, "type") != Some("userMessage") {
            return;
        }
        let Some(key) = text(item, "clientId").filter(|key| !key.is_empty()) else {
            return;
        };
        if let Some(own) = self.own_row(item) {
            let id = row_id(text(item, "id").unwrap_or_default(), turn);
            if let Some(row) = rows.iter_mut().find(|row| row.id == id) {
                row.body = own;
            }
        }
        self.server_has(key, &words_of(item));
    }

    /// The oldest `order` memory's pages give: what is older is the history's to give.
    pub(super) fn memory_floor(&self) -> u64 {
        if !self.items.has_dropped() && self.older.is_none() {
            return 0;
        }
        match self.history_boundary() {
            HistoryBoundary::Before { item, .. } => {
                self.items.get(&item).map_or(0, |entry| entry.item.order)
            }
            _ => 0,
        }
    }

    /// The conversation has a past, and none of it was read here.
    fn is_past_unread(&self) -> bool {
        let is_new = matches!(self.start, CodexStart::New | CodexStart::Unheard { .. });
        !is_new && !self.link.has_taken_up
    }

    /// Where the official history goes on once memory's pages have run out: before the oldest
    /// turn memory has the opening message of. `reference` is that turn's official id.
    pub fn history_boundary(&self) -> HistoryBoundary {
        let is_whole = !self.items.has_dropped() && self.older.is_none();
        if is_whole && !self.is_past_unread() {
            return HistoryBoundary::None;
        }
        let oldest = self.items.iter().find(|entry| entry.reference.is_some());
        let before = oldest.and_then(|entry| {
            Some(HistoryBoundary::Before {
                item: entry.item.id.clone(),
                reference: entry.reference.clone()?,
            })
        });
        before.unwrap_or(HistoryBoundary::Latest)
    }
}
