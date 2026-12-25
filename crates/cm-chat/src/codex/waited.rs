//! Which of the commands a turn started it still waits for: a stop ends those, and leaves what
//! was only started for the person, such as a development server.
//!
//! The server never says which, so a rule does: the model left a command alone once it thought
//! or spoke after the command began, or after its last look at it, and then used another tool.
//! In doubt it waits.

use std::collections::VecDeque;

use serde_json::Value;

use super::wire::text;

/// Turns kept in mind.
const KEPT_TURNS: usize = 8;
/// Steps kept of a turn: one may go on for hours beside a server it started.
const KEPT_STEPS: usize = 4000;

/// One conversation's (or subagent's) commands, told from its notifications as they come.
#[derive(Debug, Clone, Default)]
pub(crate) struct Waited {
    /// The newest last.
    turns: VecDeque<Turn>,
}

/// What the model did in one turn, in the order it began.
#[derive(Debug, Clone)]
struct Turn {
    id: String,
    steps: Vec<Step>,
}

#[derive(Debug, Clone)]
struct Step {
    /// The item's id; a look has that of the command.
    id: String,
    /// When it began, in milliseconds. One that does not say so began with the one before it.
    at: Option<i64>,
    what: What,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum What {
    /// It thought or spoke.
    Words,
    /// A command that is not over.
    Command,
    /// Any other tool, or a command that is over.
    Tool,
    /// It looked at a command that is not over, or wrote to it. The server tells once the look
    /// is over, however long that took.
    Look,
}

impl Waited {
    /// `item/started`, `item/completed` and `item/commandExecution/terminalInteraction`, in the
    /// order they came; any other changes nothing.
    pub(crate) fn note(&mut self, method: &str, params: &Value) {
        let Some(id) = text(params, "turnId") else {
            return;
        };
        let step = params.get("item").and_then(Step::of);
        match (method, step) {
            ("item/started", Some(step)) => self.change(id, |turn| turn.begin(step)),
            ("item/completed", Some(step)) => {
                if let Some(turn) = self.known(id) {
                    turn.end(&step);
                }
            }
            ("item/commandExecution/terminalInteraction", _) => {
                if let Some(turn) = self.known(id)
                    && let Some(command) = text(params, "itemId")
                {
                    turn.look(command);
                }
            }
            _ => {}
        }
    }

    /// Told from a running turn's items instead, where their notifications were not heard: after
    /// a new connection. In doubt a command is waited for.
    pub(crate) fn reread(&mut self, turn: &str, items: &[Value]) {
        self.change(turn, |turn| turn.reread(items));
    }

    /// The commands `turn` waits for, by their items' ids, in the order they started.
    pub(crate) fn of(&self, turn: &str) -> Vec<String> {
        let known = self.turns.iter().find(|known| known.id == turn);
        known.map(Turn::waited).unwrap_or_default()
    }

    fn known(&mut self, id: &str) -> Option<&mut Turn> {
        self.turns.iter_mut().find(|turn| turn.id == id)
    }

    /// Changes the turn `id`, heard of now if never before.
    fn change(&mut self, id: &str, change: impl FnOnce(&mut Turn)) {
        if self.known(id).is_none() {
            self.turns.push_back(Turn {
                id: id.to_owned(),
                steps: Vec::new(),
            });
            if self.turns.len() > KEPT_TURNS {
                self.turns.pop_front();
            }
        }
        if let Some(turn) = self.known(id) {
            change(turn);
        }
    }
}

impl Turn {
    /// One known already is told twice, unless it began again since.
    fn begin(&mut self, mut step: Step) {
        if let Some(last) = self.last(&step.id) {
            if step.at <= last.at {
                return;
            }
            last.end();
        }
        step.at = step.at.or_else(|| self.newest());
        self.push(step);
    }

    /// The end of a command that has begun again since is told twice.
    fn end(&mut self, ended: &Step) {
        if let Some(last) = self.last(&ended.id)
            && (ended.at.is_none() || ended.at >= last.at)
        {
            last.end();
        }
    }

    /// A look has neither an id nor a time: one told twice is two of them, and the model waits.
    fn look(&mut self, command: &str) {
        let is_open = self
            .last(command)
            .is_some_and(|last| last.what == What::Command);
        if is_open {
            let at = self.newest();
            self.push(Step {
                id: command.to_owned(),
                at,
                what: What::Look,
            });
        }
    }

    /// The turn's items as the server lists them, among what was heard of it before. The list
    /// knows of no look, and may leave out commands that run.
    fn reread(&mut self, items: &[Value]) {
        for item in items {
            let Some(step) = Step::of(item) else {
                continue;
            };
            let ended = is_over(item).then(|| step.clone());
            self.begin(step);
            if let Some(ended) = ended {
                self.end(&ended);
            }
        }
        self.steps.sort_by_key(|step| step.at);
    }

    fn waited(&self) -> Vec<String> {
        self.steps
            .iter()
            .enumerate()
            .filter(|(place, step)| {
                step.what == What::Command && !self.is_left_alone(&step.id, *place)
            })
            .map(|(_, step)| step.id.clone())
            .collect()
    }

    /// Whether the model went on from the command that began at `place`.
    fn is_left_alone(&self, command: &str, place: usize) -> bool {
        let looked = self
            .steps
            .iter()
            .rposition(|step| step.what == What::Look && step.id == command);
        let since = looked.unwrap_or(place).max(place);
        self.steps
            .iter()
            .skip(since + 1)
            .skip_while(|step| step.what != What::Words)
            .any(|step| matches!(step.what, What::Command | What::Tool))
    }

    /// The item `id` as it began last.
    fn last(&mut self, id: &str) -> Option<&mut Step> {
        self.steps
            .iter_mut()
            .rfind(|step| step.id == id && step.what != What::Look)
    }

    fn newest(&self) -> Option<i64> {
        self.steps.iter().filter_map(|step| step.at).max()
    }

    /// Past the bound the oldest step gives way, a command that is not over last of all.
    fn push(&mut self, step: Step) {
        if self.steps.len() >= KEPT_STEPS {
            let is_spare = |step: &Step| step.what != What::Command;
            let oldest = self.steps.iter().position(is_spare).unwrap_or(0);
            self.steps.remove(oldest);
        }
        self.steps.push(step);
    }
}

impl Step {
    /// None for the person's words, which change nothing.
    fn of(item: &Value) -> Option<Self> {
        let what = match text(item, "type")? {
            "userMessage" => return None,
            "reasoning" | "agentMessage" => What::Words,
            "commandExecution" => What::Command,
            _ => What::Tool,
        };
        Some(Self {
            id: text(item, "id")?.to_owned(),
            at: item.get("startedAtMs").and_then(Value::as_i64),
            what,
        })
    }

    fn end(&mut self) {
        if self.what == What::Command {
            self.what = What::Tool;
        }
    }
}

/// Whether an item of the server's list is over.
fn is_over(item: &Value) -> bool {
    item.get("completedAtMs").is_some_and(Value::is_number)
        || text(item, "status").is_some_and(|status| status != "inProgress")
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};

    use pretty_assertions::assert_eq;
    use proptest::prelude::*;
    use serde_json::json;

    use super::*;

    const LOOK: &str = "item/commandExecution/terminalInteraction";

    /// Seven turns as the official server told them: the turn, what became of which item, and
    /// when that item began, in milliseconds. `stopped` is where a turn was stopped.
    const TOLD: &[(&str, &str, &str, &str, i64)] = &[
        ("1", "started", "userMessage", "u1", 88_510),
        ("1", "completed", "userMessage", "u1", 88_510),
        ("1", "started", "commandExecution", "a1", 88_792),
        ("1", "started", "agentMessage", "m1", 89_172),
        ("1", "completed", "agentMessage", "m1", 89_172),
        ("1", "started", "commandExecution", "b1", 89_416),
        ("1", "stopped", "", "", 0),
        ("1", "completed", "commandExecution", "b1", 89_416),
        ("2", "started", "userMessage", "u2", 90_128),
        ("2", "completed", "userMessage", "u2", 90_128),
        ("1", "completed", "commandExecution", "a1", 88_792),
        ("2", "started", "commandExecution", "a2", 90_345),
        ("2", "started", "reasoning", "r2", 91_918),
        ("2", "completed", "reasoning", "r2", 91_918),
        ("2", "stopped", "", "", 0),
        ("2", "completed", "commandExecution", "a2", 90_345),
        ("3", "started", "userMessage", "u3", 96_155),
        ("3", "completed", "userMessage", "u3", 96_155),
        ("3", "started", "commandExecution", "a3", 96_390),
        ("3", "started", "agentMessage", "m3", 96_708),
        ("3", "stopped", "", "", 0),
        ("3", "completed", "commandExecution", "a3", 96_390),
        ("4", "started", "userMessage", "u4", 97_788),
        ("4", "completed", "userMessage", "u4", 97_788),
        ("4", "started", "commandExecution", "exec-784e", 98_021),
        ("4", "started", "commandExecution", "exec-d26f", 98_021),
        ("4", "stopped", "", "", 0),
        ("4", "completed", "commandExecution", "exec-784e", 98_021),
        ("4", "completed", "commandExecution", "exec-d26f", 98_021),
        ("5", "started", "userMessage", "u5", 98_658),
        ("5", "completed", "userMessage", "u5", 98_658),
        ("5", "started", "commandExecution", "a5", 98_858),
        ("5", "started", "agentMessage", "m5", 99_190),
        ("5", "completed", "agentMessage", "m5", 99_190),
        ("6", "started", "userMessage", "u6", 99_320),
        ("6", "completed", "userMessage", "u6", 99_320),
        ("6", "started", "commandExecution", "b5", 99_538),
        ("6", "stopped", "", "", 0),
        ("6", "completed", "commandExecution", "b5", 99_538),
        ("5", "completed", "commandExecution", "a5", 98_858),
        ("7", "started", "userMessage", "u7", 100_172),
        ("7", "completed", "userMessage", "u7", 100_172),
        ("7", "started", "commandExecution", "a6", 100_387),
        ("7", "started", "commandExecution", "b6", 100_913),
        ("7", "stopped", "", "", 0),
        ("7", "completed", "commandExecution", "a6", 100_387),
        ("7", "completed", "commandExecution", "b6", 100_913),
    ];

    /// A notification: its method and its `params`, short of what the rule does not read.
    type Note = (&'static str, Value);

    fn item(kind: &str, id: &str, at: i64) -> Value {
        json!({ "type": kind, "id": id, "startedAtMs": at, "completedAtMs": null })
    }

    fn over(kind: &str, id: &str, at: i64) -> Value {
        json!({ "type": kind, "id": id, "startedAtMs": at, "completedAtMs": at + 1 })
    }

    fn started(turn: &str, kind: &str, id: &str, at: i64) -> Note {
        let item = item(kind, id, at);
        let params = json!({ "item": item, "threadId": "th", "turnId": turn, "startedAtMs": at });
        ("item/started", params)
    }

    fn completed(turn: &str, kind: &str, id: &str, at: i64) -> Note {
        let item = over(kind, id, at);
        let ended = at + 1;
        let params =
            json!({ "item": item, "threadId": "th", "turnId": turn, "completedAtMs": ended });
        ("item/completed", params)
    }

    fn looked(turn: &str, command: &str) -> Note {
        let params = json!({
            "threadId": "th",
            "turnId": turn,
            "itemId": command,
            "processId": "7106",
            "stdin": "",
        });
        (LOOK, params)
    }

    fn hear(waited: &mut Waited, notes: &[Note]) {
        for (method, params) in notes {
            waited.note(method, params);
        }
    }

    fn heard(notes: &[Note]) -> Waited {
        let mut waited = Waited::default();
        hear(&mut waited, notes);
        waited
    }

    /// All that was told until `turn` was stopped.
    fn until_stopped(turn: &str) -> Vec<Note> {
        TOLD.iter()
            .take_while(|(of, what, ..)| (*of, *what) != (turn, "stopped"))
            .filter_map(|(of, what, kind, id, at)| match *what {
                "started" => Some(started(of, kind, id, *at)),
                "completed" => Some(completed(of, kind, id, *at)),
                _ => None,
            })
            .collect()
    }

    /// What the stop of `turn` ends.
    fn ended_with(turn: &str) -> Vec<String> {
        heard(&until_stopped(turn)).of(turn)
    }

    #[test]
    fn leaves_a_server_the_model_spoke_of_and_went_on_from() {
        assert_eq!(ended_with("1"), ["b1"]);
    }

    #[test]
    fn ends_a_long_command_it_looks_at_again_and_again() {
        assert_eq!(ended_with("2"), ["a2"]);
    }

    #[test]
    fn ends_a_long_command_it_only_talks_about() {
        assert_eq!(ended_with("3"), ["a3"]);
    }

    #[test]
    fn ends_both_of_two_commands_at_once() {
        assert_eq!(ended_with("4"), ["exec-784e", "exec-d26f"]);
    }

    #[test]
    fn leaves_a_server_of_an_earlier_turn() {
        assert_eq!(ended_with("6"), ["b5"]);
    }

    #[test]
    fn ends_both_of_two_commands_in_a_row_without_a_word_between_them() {
        assert_eq!(ended_with("7"), ["a6", "b6"]);
    }

    #[test]
    fn waits_again_for_a_command_it_looks_at_again() {
        let mut waited = heard(&[
            started("t", "commandExecution", "a1", 47_526),
            started("t", "reasoning", "r2", 48_674),
            looked("t", "a1"),
            started("t", "agentMessage", "m3", 56_520),
        ]);
        assert_eq!(waited.of("t"), ["a1"]);
        hear(
            &mut waited,
            &[
                started("t", "commandExecution", "c3", 58_109),
                completed("t", "commandExecution", "c3", 58_109),
                started("t", "agentMessage", "m4", 59_958),
            ],
        );
        assert!(waited.of("t").is_empty());
        hear(&mut waited, &[looked("t", "a1")]);
        assert_eq!(waited.of("t"), ["a1"]);
    }

    #[test]
    fn a_look_at_an_earlier_turns_command_makes_it_none_of_this_turns() {
        let waited = heard(&[
            started("before", "commandExecution", "c2", 1),
            started("now", "commandExecution", "d1", 2),
            looked("now", "c2"),
        ]);
        assert_eq!(waited.of("now"), ["d1"]);
    }

    #[test]
    fn a_command_that_is_over_begins_again_only_later() {
        let first = [
            started("t", "commandExecution", "c1", 100),
            completed("t", "commandExecution", "c1", 100),
        ];
        let mut waited = heard(&first);
        hear(&mut waited, &first[..1]);
        assert!(waited.of("t").is_empty(), "told twice");
        hear(&mut waited, &[started("t", "commandExecution", "c1", 300)]);
        assert_eq!(waited.of("t"), ["c1"]);
        hear(&mut waited, &first);
        assert_eq!(waited.of("t"), ["c1"], "the end of the one before");
    }

    #[test]
    fn keeps_the_last_eight_turns_in_mind() {
        let turns: Vec<String> = (0..9).map(|turn| format!("turn-{turn}")).collect();
        let mut waited = Waited::default();
        for turn in &turns {
            hear(&mut waited, &[started(turn, "commandExecution", "a", 1)]);
        }
        let kept: Vec<usize> = turns.iter().map(|turn| waited.of(turn).len()).collect();
        assert_eq!(kept, [0, 1, 1, 1, 1, 1, 1, 1, 1]);
    }

    #[test]
    fn a_turn_of_many_steps_keeps_to_its_bound_and_to_the_rule() {
        let mut waited = heard(&[started("t", "commandExecution", "server", 0)]);
        for at in 1..=i64::try_from(KEPT_STEPS).unwrap() + 100 {
            let kind = ["reasoning", "fileChange"][usize::from(at % 2 == 0)];
            hear(&mut waited, &[started("t", kind, &format!("i{at}"), at)]);
        }
        assert!(waited.of("t").is_empty());
        let last = started("t", "commandExecution", "last", i64::MAX);
        hear(&mut waited, &[last]);
        assert_eq!(waited.of("t"), ["last"]);
        assert_eq!(waited.turns[0].steps.len(), KEPT_STEPS);
    }

    /// A running turn as `thread/resume` lists it.
    fn page() -> Vec<Value> {
        vec![
            over("userMessage", "u1", 75_513),
            json!({
                "type": "commandExecution",
                "id": "a1",
                "status": "inProgress",
                "startedAtMs": 77_717,
                "completedAtMs": null,
            }),
            over("agentMessage", "m1", 78_562),
            json!({
                "type": "commandExecution",
                "id": "c1",
                "status": "completed",
                "startedAtMs": 79_231,
                "completedAtMs": 79_820,
            }),
            over("agentMessage", "m2", 81_226),
            json!({
                "type": "commandExecution",
                "id": "b1",
                "status": "inProgress",
                "startedAtMs": 82_006,
                "completedAtMs": null,
            }),
        ]
    }

    #[test]
    fn reads_a_turn_it_never_heard_from_the_servers_list() {
        let mut waited = Waited::default();
        waited.reread("t", &page());
        assert_eq!(waited.of("t"), ["b1"]);

        let mut any_order = page();
        any_order.reverse();
        let mut waited = Waited::default();
        waited.reread("t", &any_order);
        assert_eq!(waited.of("t"), ["b1"]);
    }

    #[test]
    fn goes_by_the_lists_own_order_where_it_has_no_times() {
        let mut items = page();
        for item in &mut items {
            let fields = item.as_object_mut().unwrap();
            fields.remove("startedAtMs");
            fields.remove("completedAtMs");
        }
        let mut waited = Waited::default();
        waited.reread("t", &items);
        assert_eq!(waited.of("t"), ["b1"]);
    }

    #[test]
    fn puts_the_servers_list_together_with_what_it_heard() {
        let before = [
            started("t", "commandExecution", "a1", 77_717),
            started("t", "agentMessage", "m1", 78_562),
        ];
        let mut waited = heard(&before);
        waited.reread("t", &page());
        assert_eq!(waited.of("t"), ["b1"], "it went on while nobody listened");

        // Commands that run are not on every list.
        let mut waited = heard(&before);
        waited.reread("t", &page()[2..5]);
        assert!(waited.of("t").is_empty());

        // No list tells of a look.
        let mut waited = heard(&before);
        hear(
            &mut waited,
            &[
                started("t", "commandExecution", "c1", 79_231),
                looked("t", "a1"),
            ],
        );
        waited.reread("t", &page()[..4]);
        assert_eq!(waited.of("t"), ["a1"]);
    }

    #[test]
    fn makes_nothing_of_what_it_cannot_read() {
        let mut waited = Waited::default();
        for params in [
            Value::Null,
            json!([]),
            json!({ "turnId": 3, "item": item("commandExecution", "a1", 1) }),
            json!({ "turnId": "t" }),
            json!({ "turnId": "t", "itemId": 7 }),
            json!({ "turnId": "t", "item": { "type": "commandExecution" } }),
            json!({ "turnId": "t", "item": { "id": "a1", "startedAtMs": 1 } }),
        ] {
            for method in ["item/started", "item/completed", LOOK, "turn/started"] {
                waited.note(method, &params);
            }
        }
        waited.reread("t", &[Value::Null, json!({ "id": "a1" }), json!("text")]);
        assert!(waited.of("t").is_empty());
        assert!(waited.of("never heard of").is_empty());
    }

    fn pass(state: &mut BTreeMap<String, &'static str>, from: &str, to: &'static str) {
        for how in state.values_mut().filter(|how| **how == from) {
            *how = to;
        }
    }

    /// The rule word for word as it was tried on the official server.
    fn as_tried(notes: &[Note], turn: &str) -> BTreeSet<String> {
        let mut state: BTreeMap<String, &'static str> = BTreeMap::new();
        for (method, params) in notes {
            if text(params, "turnId") != Some(turn) {
                continue;
            }
            let item = &params["item"];
            let id = text(item, "id").unwrap_or_default();
            match (*method, text(item, "type").unwrap_or_default()) {
                (LOOK, _) => {
                    let command = text(params, "itemId").unwrap_or_default();
                    if let Some(how) = state.get_mut(command) {
                        *how = "waited for";
                    }
                }
                ("item/completed", "commandExecution") => {
                    state.remove(id);
                }
                ("item/started", "reasoning" | "agentMessage") => {
                    pass(&mut state, "waited for", "spoken since");
                }
                ("item/started", kind) if kind != "userMessage" => {
                    pass(&mut state, "spoken since", "left alone");
                    if kind == "commandExecution" {
                        state.insert(id.to_owned(), "waited for");
                    }
                }
                _ => {}
            }
        }
        state.retain(|_, how| *how != "left alone");
        state.into_keys().collect()
    }

    #[test]
    fn says_what_the_rule_said_at_every_stop_that_was_tried() {
        for turn in ["1", "2", "3", "4", "6", "7"] {
            let notes = until_stopped(turn);
            let said: BTreeSet<String> = ended_with(turn).into_iter().collect();
            assert_eq!(said, as_tried(&notes, turn), "turn {turn}");
        }
    }

    /// A turn that goes any way: what the model does next, and with which of four commands.
    fn course() -> impl Strategy<Value = Vec<(u8, u8)>> {
        prop::collection::vec((0..6_u8, 0..4_u8), 0..60)
    }

    fn notes_of(steps: &[(u8, u8)]) -> Vec<Note> {
        let mut began: BTreeMap<u8, i64> = BTreeMap::new();
        let mut notes = Vec::new();
        for ((what, which), at) in steps.iter().zip(0_i64..) {
            let command = format!("c{which}");
            let other = format!("i{at}");
            notes.push(match what {
                0 => started("t", "userMessage", &other, at),
                1 => started("t", "agentMessage", &other, at),
                2 => started("t", "fileChange", &other, at),
                3 => {
                    began.insert(*which, at);
                    started("t", "commandExecution", &command, at)
                }
                4 => {
                    let since = began.get(which).copied().unwrap_or(at);
                    completed("t", "commandExecution", &command, since)
                }
                _ => looked("t", &command),
            });
        }
        notes
    }

    /// The turn's items as the server would list them.
    fn listed(notes: &[Note]) -> Vec<Value> {
        let mut items: Vec<Value> = Vec::new();
        for (method, params) in notes {
            let told = &params["item"];
            if *method == "item/started" {
                items.push(told.clone());
            } else if let Some(known) = items.iter_mut().rfind(|item| item["id"] == told["id"]) {
                *known = told.clone();
            }
        }
        items
    }

    proptest! {
        #[test]
        fn says_what_the_rule_says_of_any_turn(steps in course()) {
            let notes = notes_of(&steps);
            let said: BTreeSet<String> = heard(&notes).of("t").into_iter().collect();
            prop_assert_eq!(said, as_tried(&notes, "t"));
        }

        #[test]
        fn is_not_misled_by_what_is_told_twice(steps in course(), again in 0..60_usize) {
            let notes = notes_of(&steps);
            let mut waited = heard(&notes);
            let before = waited.of("t");
            let twice = notes.iter().filter(|(method, _)| *method != LOOK);
            for (method, params) in twice.take(again) {
                waited.note(method, params);
            }
            prop_assert_eq!(waited.of("t"), before);
        }

        #[test]
        fn says_the_same_from_the_servers_list(steps in course()) {
            let mut notes = notes_of(&steps);
            notes.retain(|(method, _)| *method != LOOK);
            let mut waited = Waited::default();
            waited.reread("t", &listed(&notes));
            prop_assert_eq!(waited.of("t"), heard(&notes).of("t"));
        }
    }
}
