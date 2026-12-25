//! A message the recording has no turn for: the server lost it, and the engine sends it again. It
//! gets a small turn of its own, which stands in the server's history from then on.

use serde_json::{Value, json};

use super::ours::Said;
use super::player::Player;
use super::turn::Turn;

impl Player<'_> {
    /// Whether nothing more comes of a message the server took: its turn is over without it, or
    /// the recording is.
    pub(super) fn is_lost(&self, said: &Said) -> bool {
        let thread = self.thread();
        let (kept, reverted) = (self.records.of(thread), self.records.reverted(thread));
        let mut turns = kept.iter().chain(reverted);
        let turn = turns.find(|turn| turn.id == said.turn);
        let is_over = turn.is_some_and(|turn| !turn.is_running());
        said.item.is_none() && (is_over || self.current >= self.part.last)
    }

    /// The server's turn for the message in `params`, from its answer to the end.
    pub(super) fn give_own_turn(&mut self, id: &Value, params: &Value) {
        let is_known = |said: &Said| params["clientUserMessageId"] == said.key;
        let is_from_here = self.is_shaken || self.said.iter().any(is_known);
        assert!(is_from_here, "nobody said it: {params}");
        self.own_turns += 1;
        let name = |part: u32| format!("01b00000-0000-7000-{part}-{:012x}", self.own_turns);
        let thread = self.thread().to_owned();
        let now = self.harness.now;
        let mut turn = Turn::new(&name(8000), &self.part.link);
        turn.is_own = true;
        turn.hear(&json!({ "startedAt": now / 1000 }));
        let told = bare(&turn);
        self.harness.answer(id, json!({ "turn": told }));
        self.harness
            .note("turn/started", json!({ "threadId": thread, "turn": told }));

        let mut message = json!({
            "type": "userMessage",
            "id": name(9000),
            "clientId": params["clientUserMessageId"],
            "content": params["input"],
            "startedAtMs": now,
            "completedAtMs": null,
        });
        for (method, time) in [
            ("item/started", "startedAtMs"),
            ("item/completed", "completedAtMs"),
        ] {
            message[time] = json!(now);
            let told = json!({ "threadId": thread, "turnId": turn.id, "item": message });
            self.harness.note(method, told);
        }
        turn.hear_item(&message, true, true);

        turn.hear(&json!({ "status": "completed", "completedAt": now / 1000, "durationMs": 0 }));
        let told = bare(&turn);
        self.records.of_mut(&thread).push(turn);
        self.harness.note(
            "turn/completed",
            json!({ "threadId": thread, "turn": told }),
        );
    }
}

/// The turn as notes tell it: without its items.
fn bare(turn: &Turn) -> Value {
    let mut told = turn.tell(false);
    told["items"] = json!([]);
    told["itemsView"] = json!("notLoaded");
    told
}
