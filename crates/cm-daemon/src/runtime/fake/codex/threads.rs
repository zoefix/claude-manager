//! The conversations of a simulated account's Codex: what its service answers about them and tells
//! everybody of them, as release 0.180.0 does. A test says which there are; they stay when Linux
//! stops, as `~/.codex` does.

use std::collections::HashMap;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use jiff::Timestamp;
use serde_json::{Value, json};

use super::official::refusal;
use crate::codex::official::Turns;

/// The most the program gives at once, and takes ids of.
const PAGE: usize = 100;
/// How much of a picture a line of the relay has here; far less than the real one's, so that a
/// small one comes in several. Whole groups of base64, so that the pieces are one text.
const PIECE: usize = 24;
/// What is listed where a request does not say.
const KINDS: [&str; 2] = ["cli", "vscode"];

/// What everybody connected is told.
pub(super) type News = (&'static str, Value);

#[derive(Default)]
pub(super) struct Threads(Vec<Thread>);

struct Thread {
    /// As the program lists it.
    row: Value,
    turns: Turns,
    is_archived: bool,
    /// A program of its own goes on with it in a terminal, of which the service knows nothing.
    is_busy_elsewhere: bool,
    /// Its last turn was told to plan.
    is_planning: bool,
    /// The pictures of its messages, by the name and the place that the relay finds each at.
    pictures: HashMap<(String, u64), Vec<u8>>,
}

impl Threads {
    /// It has the one `row` names from now on, or it reads so; what `row` leaves out stays, or is
    /// made up. `isArchived` and `isBusyElsewhere` are not the program's own words.
    pub(super) fn put(&mut self, row: Value) {
        let id = row["id"].as_str().unwrap_or_default().to_owned();
        let at = self.at(&id).unwrap_or_else(|| {
            self.0.push(Thread {
                row: blank_row(&id),
                turns: Turns::default(),
                is_archived: false,
                is_busy_elsewhere: false,
                is_planning: false,
                pictures: HashMap::new(),
            });
            self.0.len() - 1
        });
        let Value::Object(mut changes) = row else {
            return;
        };
        let thread = &mut self.0[at];
        if let Some(is_archived) = changes.remove("isArchived") {
            thread.is_archived = is_archived == true;
        }
        if let Some(is_busy) = changes.remove("isBusyElsewhere") {
            thread.is_busy_elsewhere = is_busy == true;
        }
        if let Some(row) = thread.row.as_object_mut() {
            row.extend(changes);
        }
    }

    /// These are all the turns that the one of this id has had.
    pub(super) fn put_turns(&mut self, id: &str, turns: Turns) {
        if let Some(at) = self.at(id) {
            self.0[at].turns = turns;
        }
    }

    /// A message of the one of this id has this picture there.
    pub(super) fn put_picture(&mut self, id: &str, reference: &str, index: u32, bytes: &[u8]) {
        if let Some(at) = self.at(id) {
            let place = (reference.to_owned(), index.into());
            self.0[at].pictures.insert(place, bytes.to_vec());
        }
    }

    /// What the relay itself says to `asked`, its `read_image`: the picture piece by piece, or
    /// that there is none.
    pub(super) fn read_picture(&self, asked: &Value) -> Vec<Value> {
        let request = &asked["requestId"];
        let find = || {
            let thread = &self.0[self.at(asked["id"].as_str()?)?];
            let place = (asked["ref"].as_str()?.to_owned(), asked["index"].as_u64()?);
            thread.pictures.get(&place)
        };
        let Some(bytes) = find() else {
            return vec![json!({ "type": "history_failed", "requestId": request })];
        };
        let piece = |piece: &[u8]| {
            let data = STANDARD.encode(piece);
            json!({ "type": "history_image_chunk", "requestId": request, "data": data })
        };
        let mut lines: Vec<_> = bytes.chunks(PIECE).map(piece).collect();
        lines.push(json!({
            "type": "history_image_end",
            "requestId": request,
            "chunks": lines.len(),
            "mediaType": "image/png",
        }));
        lines
    }

    /// The one of this id as it is now, with `isArchived`; `None` where there is none.
    pub(super) fn get(&self, id: &str) -> Option<Value> {
        let thread = &self.0[self.at(id)?];
        let mut row = thread.row.clone();
        row["isArchived"] = json!(thread.is_archived);
        Some(row)
    }

    /// How the one of this id stands: `{type, …}`.
    pub(super) fn put_status(&mut self, id: &str, status: Value) {
        if let Some(at) = self.at(id) {
            self.0[at].row["status"] = status;
        }
    }

    pub(super) fn begin_turn(&mut self, id: &str, turn: Value) {
        if let Some(at) = self.at(id) {
            self.0[at].turns.0.push(turn);
        }
    }

    /// How many turns the one of this id has had.
    pub(super) fn turns_of(&self, id: &str) -> u32 {
        self.at(id).map_or(0, |at| self.0[at].turns.0.len() as u32)
    }

    /// The row of one that somebody opens to go on with it.
    pub(super) fn taken_up(&self, id: &str) -> Result<Value, Value> {
        Ok(self.unarchived(id)?.written()?.row.clone())
    }

    /// The row of the one that a copy is made of, and the turns that the copy has: those before
    /// `turn`, or all. What still ran in it ends there.
    pub(super) fn copied(&self, id: &str, turn: Option<&str>) -> Result<(Value, Turns), Value> {
        let from = self.unarchived(id)?;
        let mut turns = from.turns.clone();
        if let Some(turn) = turn {
            let at = turns.0.iter().position(|had| had["id"] == turn);
            let at = at.ok_or_else(|| refusal(-32600, &format!("turn not found: {turn}")))?;
            turns.0.truncate(at);
        }
        for turn in &mut turns.0 {
            if turn["status"] == "inProgress" {
                turn["status"] = json!("interrupted");
            }
        }
        Ok((from.row.clone(), turns))
    }

    /// Whether the one of this id plans from now on; `true` where that is another way than before.
    pub(super) fn put_planning(&mut self, id: &str, is_planning: bool) -> bool {
        let Some(at) = self.at(id) else {
            return false;
        };
        std::mem::replace(&mut self.0[at].is_planning, is_planning) != is_planning
    }

    pub(super) fn is_planning(&self, id: &str) -> bool {
        self.at(id).is_some_and(|at| self.0[at].is_planning)
    }

    /// Item `item` of a turn as it reads now.
    pub(super) fn item(&self, id: &str, turn: &str, item: &Value) -> Option<&Value> {
        let turns = &self.0[self.at(id)?].turns.0;
        let turn = turns.iter().find(|known| known["id"] == turn)?;
        let mut items = turn["items"].as_array()?.iter();
        items.find(|known| known["id"] == *item)
    }

    /// A new one comes after those that the turn has.
    pub(super) fn put_item(&mut self, id: &str, turn: &str, item: Value) {
        let turn = self.turn(id, turn);
        let Some(items) = turn.and_then(|turn| turn["items"].as_array_mut()) else {
            return;
        };
        match items.iter_mut().find(|known| known["id"] == item["id"]) {
            Some(known) => *known = item,
            None => items.push(item),
        }
    }

    /// The turn is over; as the program tells that, with the last of what it said.
    pub(super) fn end_turn(
        &mut self,
        id: &str,
        turn: &str,
        status: &str,
        error: Option<Value>,
    ) -> Value {
        if let Some(at) = self.at(id) {
            self.0[at].changed();
        }
        let Some(turn) = self.turn(id, turn) else {
            return Value::Null;
        };
        let now = Timestamp::now().as_second();
        turn["status"] = json!(status);
        turn["error"] = error.unwrap_or_default();
        turn["completedAt"] = json!(now);
        turn["durationMs"] = json!((now - turn["startedAt"].as_i64().unwrap_or(now)) * 1000);
        let mut told = turn.clone();
        let items = turn["items"].as_array().map_or(&[][..], Vec::as_slice);
        let last = items.iter().rfind(|item| item["type"] == "agentMessage");
        told["items"] = json!(last.into_iter().collect::<Vec<_>>());
        told["itemsView"] = json!("summary");
        told
    }

    /// Nobody was there any more to say how the turn ended.
    pub(super) fn lose_turn(&mut self, id: &str, turn: &str) {
        if let Some(turn) = self.turn(id, turn) {
            turn["status"] = json!("interrupted");
        }
    }

    fn turn(&mut self, id: &str, turn: &str) -> Option<&mut Value> {
        let at = self.at(id)?;
        let mut turns = self.0[at].turns.0.iter_mut();
        turns.find(|known| known["id"] == turn)
    }

    /// The messages that one was given, or only `turn` of it, oldest first.
    pub(super) fn given(&self, id: &str, turn: Option<&str>) -> Vec<String> {
        let turns = self.at(id).map(|at| &self.0[at].turns.0[..]);
        let turns = turns.unwrap_or_default().iter();
        let wanted = turns.filter(|known| turn.is_none_or(|turn| known["id"] == turn));
        let items = wanted.filter_map(|turn| turn["items"].as_array()).flatten();
        let messages = items.filter(|item| item["type"] == "userMessage");
        messages.map(|item| words_of(&item["content"])).collect()
    }

    /// The program did so by itself in a terminal, which nobody is told of.
    pub(super) fn lose(&mut self, id: &str) {
        self.0.retain(|thread| thread.id() != id);
    }

    pub(super) fn forget(&mut self) {
        self.0.clear();
    }

    /// `None` for a request about something else.
    pub(super) fn answer(
        &mut self,
        method: &str,
        params: &Value,
    ) -> Option<Result<(Value, Option<News>), Value>> {
        let id = params["threadId"].as_str().unwrap_or_default();
        let done = |news: &'static str| Ok((json!({}), Some((news, json!({ "threadId": id })))));
        Some(match method {
            "thread/list" => self.list(params).map(|page| (page, None)),
            "thread/name/set" => match self.listed(id, false) {
                Ok(_) if is_blank(&params["name"]) => {
                    Err(refusal(-32600, "thread name must not be empty"))
                }
                Ok(thread) => {
                    thread.row["name"] = params["name"].clone();
                    let news = json!({ "threadId": id, "threadName": params["name"] });
                    Ok((json!({}), Some(("thread/name/updated", news))))
                }
                Err(error) => Err(error),
            },
            "thread/archive" => self.archive(id).and_then(|()| done("thread/archived")),
            "thread/unarchive" => self.listed(id, true).map(|thread| {
                thread.is_archived = false;
                let news = json!({ "threadId": id });
                (
                    json!({ "thread": thread.row }),
                    Some(("thread/unarchived", news)),
                )
            }),
            "thread/delete" => self.delete(id).and_then(|()| done("thread/deleted")),
            // Of an archived one too.
            "thread/read" | "thread/turns/list" | "thread/items/list" => match self.at(id) {
                Some(at) if method == "thread/read" => {
                    Ok((json!({ "thread": self.0[at].row }), None))
                }
                Some(at) => {
                    let answer = self.0[at].turns.answer(method, params)?;
                    answer.map(|page| (page, None))
                }
                None => Err(refusal(-32600, &format!("thread not loaded: {id}"))),
            },
            _ => return None,
        })
    }

    fn at(&self, id: &str) -> Option<usize> {
        self.0.iter().position(|thread| thread.id() == id)
    }

    fn listed(&mut self, id: &str, is_archived: bool) -> Result<&mut Thread, Value> {
        let kind = if is_archived {
            "archived rollout"
        } else {
            "rollout"
        };
        let words = format!("no {kind} found for thread id {id}");
        self.0
            .iter_mut()
            .find(|thread| thread.id() == id && thread.is_archived == is_archived)
            .ok_or_else(|| refusal(-32600, &words))
    }

    fn unarchived(&self, id: &str) -> Result<&Thread, Value> {
        let thread = &self.0[self.at(id).ok_or_else(|| no_rollout(id))?];
        if thread.is_archived {
            let words = format!(
                "session {id} is archived. Run `codex unarchive {id}` to unarchive it first."
            );
            return Err(refusal(-32600, &words));
        }
        Ok(thread)
    }

    fn archive(&mut self, id: &str) -> Result<(), Value> {
        let thread = self.listed(id, false)?;
        thread.written()?;
        thread.is_archived = true;
        Ok(())
    }

    fn delete(&mut self, id: &str) -> Result<(), Value> {
        let at = self.at(id).ok_or_else(|| no_rollout(id))?;
        if self.0.iter().any(|thread| thread.row["forkedFromId"] == id) {
            let words = format!("cannot delete thread {id}: forked history still references it");
            return Err(refusal(-32600, &words));
        }
        self.0[at].written()?;
        self.0.remove(at);
        Ok(())
    }

    /// The last begun first, a page after `cursor`.
    fn list(&self, params: &Value) -> Result<Value, Value> {
        let words = |list: &Value| -> Option<Vec<String>> {
            let list = list.as_array()?.iter();
            Some(
                list.filter_map(|word| Some(word.as_str()?.to_owned()))
                    .collect(),
            )
        };
        let wanted = words(&params["includedThreadIds"]);
        if wanted.as_ref().is_some_and(|wanted| wanted.len() > PAGE) {
            return Err(refusal(-32602, "includedThreadIds takes at most 100 ids"));
        }
        let kinds = words(&params["sourceKinds"])
            .filter(|kinds| !kinds.is_empty())
            .unwrap_or_else(|| KINDS.map(str::to_owned).into());
        let mut found: Vec<&Thread> = self
            .0
            .iter()
            .filter(|thread| {
                let is_wanted = wanted
                    .as_ref()
                    .is_none_or(|wanted| wanted.iter().any(|id| id == thread.id()));
                let ancestor = &params["ancestorThreadId"];
                let is_kind = if ancestor.is_null() {
                    let kind = thread.kind();
                    kind.is_some_and(|kind| kinds.iter().any(|wanted| wanted == kind))
                } else {
                    // It does not find a review so.
                    thread.row["parentThreadId"] == *ancestor && !thread.is_review()
                };
                is_wanted && is_kind && thread.is_archived == (params["archived"] == true)
            })
            .collect();
        found.sort_by_key(|thread| std::cmp::Reverse(thread.row["createdAt"].as_i64()));
        let limit = params["limit"].as_u64().unwrap_or(25).clamp(1, PAGE as u64) as usize;
        let start = params["cursor"]
            .as_str()
            .and_then(|cursor| cursor.parse().ok())
            .unwrap_or(0);
        let rows = found.iter().skip(start).take(limit).map(|thread| {
            let mut row = thread.row.clone();
            // The list never says so, nor any turns, nor whose a review is.
            (row["forkedFromId"], row["turns"]) = (Value::Null, json!([]));
            if thread.is_review() {
                row["parentThreadId"] = Value::Null;
            }
            row
        });
        let next = start + limit;
        Ok(json!({
            "data": rows.collect::<Vec<_>>(),
            "readStates": {},
            "nextCursor": (next < found.len()).then(|| next.to_string()),
            "backwardsCursor": null,
        }))
    }
}

impl Thread {
    fn id(&self) -> &str {
        self.row["id"].as_str().unwrap_or_default()
    }

    /// What it goes by where only some kinds are listed.
    fn kind(&self) -> Option<&str> {
        if self.is_review() {
            return Some("subAgentReview");
        }
        self.row["source"].as_str()
    }

    fn is_review(&self) -> bool {
        self.row["source"]["subAgent"] == "review"
    }

    /// Itself, where no other program writes it.
    fn written(&self) -> Result<&Self, Value> {
        if self.is_busy_elsewhere {
            let words = format!("thread {} already has an active writer", self.id());
            return Err(refusal(-32600, &words));
        }
        Ok(self)
    }

    /// Later than before, though the program counts whole seconds and a test does not wait.
    fn changed(&mut self) {
        let before = self.row["updatedAt"].as_i64().unwrap_or_default();
        let now = Timestamp::now().as_second().max(before + 1);
        self.row["updatedAt"] = json!(now);
    }
}

fn no_rollout(id: &str) -> Value {
    refusal(-32600, &format!("no rollout found for thread id {id}"))
}

/// The row of one that says nothing of itself yet.
pub(super) fn blank_row(id: &str) -> Value {
    json!({
        "id": id, "sessionId": id, "forkedFromId": null, "parentThreadId": null,
        "attachedToThreadId": null, "preview": "", "ephemeral": false, "historyMode": "paginated",
        "modelProvider": "openai", "createdAt": 0, "updatedAt": 0, "recencyAt": null,
        "status": { "type": "notLoaded" }, "cwd": "/home/user", "cliVersion": super::VERSION,
        "source": "vscode", "name": null, "turns": [],
    })
}

/// The texts of a message.
pub(super) fn words_of(content: &Value) -> String {
    let parts = content.as_array().map_or(&[][..], Vec::as_slice).iter();
    let texts = parts.filter_map(|part| part["text"].as_str());
    texts.collect::<Vec<_>>().join("\n")
}

/// What the list has of a conversation that a message of `content` began.
pub(super) fn preview_of(content: &Value) -> String {
    let words = words_of(content);
    if words.trim().is_empty() {
        "[Image]".to_owned()
    } else {
        words
    }
}

fn is_blank(name: &Value) -> bool {
    name.as_str().unwrap_or_default().trim().is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIRST: &str = "01a2a27a-e147-7863-b5d1-9c1962e8cee8";
    const FORK: &str = "01a2a27a-e2d7-7c91-8af3-68f05c719ae6";
    const HELPER: &str = "01a2a27a-e66e-7281-9b57-fb69d0b40274";
    const REVIEW: &str = "01a2a27a-ea12-7c05-9a4e-1f6d2b7c8e90";

    fn threads() -> Threads {
        let mut threads = Threads::default();
        threads.put(json!({ "id": FIRST, "createdAt": 1, "preview": "Fix it" }));
        threads.put(json!({ "id": FORK, "createdAt": 2, "forkedFromId": FIRST }));
        let helps = json!({ "subAgent": { "thread_spawn": { "parent_thread_id": FIRST } } });
        let reviews = json!({ "subAgent": "review" });
        for (at, id, source) in [(3, HELPER, helps), (4, REVIEW, reviews)] {
            threads.put(json!({
                "id": id, "createdAt": at, "source": source, "parentThreadId": FIRST,
            }));
        }
        threads
    }

    fn ask(threads: &mut Threads, method: &str, params: Value) -> Result<Value, Value> {
        let answer = threads.answer(method, &params).expect("one of its own");
        answer.map(|(answer, _)| answer)
    }

    fn ids(threads: &mut Threads, params: Value) -> Vec<String> {
        let page = ask(threads, "thread/list", params).unwrap();
        let rows = page["data"].as_array().unwrap().iter();
        rows.map(|row| row["id"].as_str().unwrap().to_owned())
            .collect()
    }

    #[test]
    fn it_lists_what_it_is_asked_for_page_by_page() {
        let mut threads = threads();
        assert_eq!(ids(&mut threads, json!({})), [FORK, FIRST]);
        assert_eq!(ids(&mut threads, json!({ "archived": true })), [""; 0]);
        let some = json!({ "includedThreadIds": [FIRST, "unknown"] });
        assert_eq!(ids(&mut threads, some), [FIRST]);
        let below = |id: &str| json!({ "ancestorThreadId": id });
        assert_eq!(ids(&mut threads, below(FIRST)), [HELPER]);
        assert_eq!(ids(&mut threads, below(FORK)), [""; 0]);
        assert_eq!(
            ids(&mut threads, json!({ "sourceKinds": ["exec"] })),
            [""; 0]
        );
        let first = ask(&mut threads, "thread/list", json!({ "limit": 1 })).unwrap();
        assert_eq!(first["data"][0]["id"], FORK);
        let next = json!({ "limit": 1, "cursor": first["nextCursor"] });
        assert_eq!(ids(&mut threads, next), [FIRST]);
        let last = ask(&mut threads, "thread/list", json!({ "limit": 2 })).unwrap();
        assert_eq!(last["nextCursor"], Value::Null);
    }

    #[test]
    fn a_review_says_whose_it_is_only_when_it_is_read_and_outlives_the_other() {
        let mut threads = threads();
        let of = |id: &str| json!({ "threadId": id });
        ask(&mut threads, "thread/delete", of(FORK)).unwrap();
        ask(&mut threads, "thread/delete", of(FIRST)).unwrap();
        let reviews = json!({ "sourceKinds": ["subAgentReview"] });
        let page = ask(&mut threads, "thread/list", reviews.clone()).unwrap();
        let row = (&page["data"][0]["id"], &page["data"][0]["parentThreadId"]);
        assert_eq!(row, (&json!(REVIEW), &Value::Null));
        let read = ask(&mut threads, "thread/read", of(REVIEW)).unwrap();
        assert_eq!(read["thread"]["parentThreadId"], FIRST);
        ask(&mut threads, "thread/delete", of(REVIEW)).unwrap();
        assert_eq!(ids(&mut threads, reviews), [""; 0]);
    }

    #[test]
    fn it_keeps_one_that_others_were_forked_from_until_those_are_gone() {
        let mut threads = threads();
        let of = |id: &str| json!({ "threadId": id });
        let refused = ask(&mut threads, "thread/delete", of(FIRST)).unwrap_err();
        let words = refused["message"].as_str().unwrap();
        assert!(words.contains("forked history still references it"));
        ask(&mut threads, "thread/archive", of(FIRST)).unwrap();
        ask(&mut threads, "thread/archive", of(FIRST)).unwrap_err();
        assert_eq!(ids(&mut threads, json!({ "archived": true })), [FIRST]);
        let named = json!({ "threadId": FIRST, "name": "Release" });
        ask(&mut threads, "thread/name/set", named).unwrap_err();
        let read = ask(&mut threads, "thread/read", of(FIRST)).unwrap();
        assert_eq!(read["thread"]["status"]["type"], "notLoaded");
        ask(&mut threads, "thread/unarchive", of(FIRST)).unwrap();
        ask(&mut threads, "thread/unarchive", of(FIRST)).unwrap_err();
        ask(&mut threads, "thread/delete", of(FORK)).unwrap();
        ask(&mut threads, "thread/delete", of(FIRST)).unwrap();
        ask(&mut threads, "thread/read", of(FIRST)).unwrap_err();
        assert_eq!(ids(&mut threads, json!({})), [""; 0]);
    }

    #[test]
    fn everybody_is_told_of_a_new_name() {
        let mut threads = threads();
        let params = json!({ "threadId": FIRST, "name": "Release" });
        let (_, news) = threads.answer("thread/name/set", &params).unwrap().unwrap();
        let told = json!({ "threadId": FIRST, "threadName": "Release" });
        assert_eq!(news, Some(("thread/name/updated", told)));
        let blank = json!({ "threadId": FIRST, "name": " " });
        ask(&mut threads, "thread/name/set", blank).unwrap_err();
        assert!(threads.answer("account/read", &json!({})).is_none());
    }
}
