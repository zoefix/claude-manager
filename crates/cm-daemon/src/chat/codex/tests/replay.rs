//! A recorded run played back: whatever the runner writes is answered with what the official
//! server said when a client of the recording asked the same, under the runner's own ids.

use std::collections::{HashMap, VecDeque};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};
use tokio::time::sleep;

use super::rig::{FakeRelay, LetGo};

pub(super) const TALK: &str = include_str!("samples/talk.jsonl");
pub(super) const FORK: &str = include_str!("samples/fork.jsonl");
pub(super) const STOP: &str = include_str!("samples/stop.jsonl");
pub(super) const CLOSE: &str = include_str!("samples/close.jsonl");
pub(super) const RESUME: &str = include_str!("samples/resume.jsonl");
pub(super) const BREAK: &str = include_str!("samples/break.jsonl");
pub(super) const BACK: &str = include_str!("samples/back.jsonl");
pub(super) const ASKED_AGAIN: &str = include_str!("samples/asked_again.jsonl");
pub(super) const BLANK: &str = include_str!("samples/blank.jsonl");
pub(super) const BLANK_BACK: &str = include_str!("samples/blank_back.jsonl");
pub(super) const STEERED: &str = include_str!("samples/steered.jsonl");
pub(super) const STEERED_BACK: &str = include_str!("samples/steered_back.jsonl");
pub(super) const LEFT: &str = include_str!("samples/left.jsonl");
pub(super) const LEFT_BACK: &str = include_str!("samples/left_back.jsonl");
pub(super) const LOST: &str = include_str!("samples/lost.jsonl");
pub(super) const LOST_BACK: &str = include_str!("samples/lost_back.jsonl");
pub(super) const FIRST: &str = include_str!("samples/first.jsonl");
pub(super) const FIRST_BACK: &str = include_str!("samples/first_back.jsonl");
pub(super) const FIRST_LOST: &str = include_str!("samples/first_lost.jsonl");
pub(super) const FIRST_LOST_BACK: &str = include_str!("samples/first_lost_back.jsonl");
pub(super) const AWAY: &str = include_str!("samples/away.jsonl");
pub(super) const AWAY_CLOSED: &str = include_str!("samples/away_closed.jsonl");
pub(super) const NEVER: &str = include_str!("samples/never.jsonl");
pub(super) const NEVER_BACK: &str = include_str!("samples/never_back.jsonl");

/// How long a relay that breaks is still there after the last it says.
const MOMENT: Duration = Duration::from_millis(100);

/// What a client of the recording wrote, and all that was said until it wrote again.
#[derive(Clone)]
struct Step {
    asked: Value,
    said: Vec<Value>,
}

pub(super) struct Recording {
    steps: VecDeque<Step>,
    /// What was refused last, and is as often as it is asked again.
    refused: Option<Step>,
    /// The recording's ids of requests, and the runner's in their place.
    ids: HashMap<String, Value>,
    /// Where the conversation is opened; none for where it was recorded.
    folder: Option<Value>,
    /// The turns the conversation was opened with; none once nobody is told them again.
    turns: Option<Value>,
    /// The relay ends as the recording does, though nothing asked it to.
    does_break: bool,
    /// How long what follows an answer takes to come.
    pause: Duration,
}

impl Recording {
    pub(super) fn of(sample: &str) -> Self {
        let mut steps: VecDeque<Step> = VecDeque::new();
        for line in sample.lines() {
            let mut line: Value = serde_json::from_str(line).unwrap();
            let message = line["message"].take();
            if line["from"] == "client" {
                let said = Vec::new();
                steps.push_back(Step {
                    asked: message,
                    said,
                });
            } else {
                let step = steps.back_mut().expect("a client begins");
                step.said.push(message);
            }
        }
        Self {
            steps,
            refused: None,
            ids: HashMap::new(),
            folder: None,
            turns: Some(json!([])),
            does_break: false,
            pause: Duration::ZERO,
        }
    }

    pub(super) fn breaking(mut self) -> Self {
        self.does_break = true;
        self
    }

    /// It breaks before anything is said to its last line.
    pub(super) fn unheard(mut self) -> Self {
        self.steps.back_mut().unwrap().said.clear();
        self.breaking()
    }

    /// The first `times` it is asked for the conversation the server does not know it.
    pub(super) fn unknown_at_first(mut self, times: usize) -> Self {
        let is_asked = |step: &Step| step.asked["method"] == "thread/resume";
        let at = self.steps.iter().position(is_asked).unwrap();
        let asked = self.steps[at].asked.clone();
        let error = json!({ "code": -32600, "message": "no rollout found for thread id" });
        let said = vec![json!({ "id": asked["id"], "error": error })];
        for _ in 0..times {
            let (asked, said) = (asked.clone(), said.clone());
            self.steps.insert(at, Step { asked, said });
        }
        self
    }

    /// It has a turn from before, too long for the answer that opened the conversation, and
    /// nobody is told the rest.
    pub(super) fn with_a_long_past(mut self) -> Self {
        let mut said = self.steps.iter_mut().flat_map(|step| &mut step.said);
        let opened = said.find(|said| said.pointer("/result/initialTurnsPage").is_some());
        let opened = opened.expect("it has no history");
        let told = json!({
            "type": "agentMessage",
            "id": "told-before",
            "text": "Once upon a time",
            "startedAtMs": 1_798_000_000_000_i64,
            "completedAtMs": 1_798_000_001_000_i64,
        });
        let turns = &mut opened["result"]["initialTurnsPage"]["data"];
        turns.as_array_mut().unwrap().push(json!({
            "id": "turn-before",
            "items": [told],
            "itemsView": "full",
            "status": "completed",
            "startedAt": 1_798_000_000,
            "completedAt": 1_798_000_001,
        }));
        let at = "/result/initialTurnsPage/data/1/items/0/text";
        opened["_cut"] = json!([{ "at": at, "total": 2_000_000 }]);
        self.turns = None;
        self
    }

    /// The conversation it takes up is in `folder`.
    pub(super) fn in_folder(mut self, folder: &str) -> Self {
        self.folder = Some(json!(folder));
        self
    }

    /// The relay opens a worktree before it is ready, and says `told` of it.
    pub(super) fn in_worktree(mut self, told: Value) -> Self {
        let init = self.steps.front_mut().unwrap();
        let opening = json!({ "type": "worktree_opening" });
        init.said.splice(..0, [opening, told]);
        self
    }

    /// The runner asks this of the relay at the end, too, and is told `said`.
    pub(super) fn then(mut self, asked: Value, said: Value) -> Self {
        let said = vec![said];
        self.steps.push_back(Step { asked, said });
        self
    }

    /// The server does not tell its history when asked for it.
    pub(super) fn with_no_history(mut self) -> Self {
        let mut steps = self.steps.iter_mut();
        let asking = steps.find(|step| step.asked["method"] == "thread/turns/list");
        let step = asking.expect("it is not asked for its history");
        let error = json!({ "code": -32603, "message": "failed to read the history" });
        step.said = vec![json!({ "id": step.asked["id"], "error": error })];
        self
    }

    /// What follows an answer comes only this long after it.
    pub(super) fn with_pauses(mut self, pause: Duration) -> Self {
        self.pause = pause;
        self
    }

    /// Only up to the client's line that `is_last` names, answered.
    pub(super) fn up_to(mut self, is_last: impl Fn(&Value) -> bool) -> Self {
        let last = self.steps.iter().position(|step| is_last(&step.asked));
        self.steps.truncate(last.expect("no such line") + 1);
        self
    }

    /// The conversation it opened, by the server's name.
    pub(super) fn thread(&self) -> String {
        let said = self.steps.iter().flat_map(|step| &step.said);
        let id = said
            .filter_map(|said| said.pointer("/result/thread/id"))
            .next_back();
        id.and_then(Value::as_str).unwrap().to_owned()
    }

    /// The turn its first message begins.
    pub(super) fn turn(&self) -> String {
        let news = self.news("turn/start");
        let started = news.iter().find(|said| said["method"] == "turn/started");
        let id = &started.unwrap()["params"]["turn"]["id"];
        id.as_str().unwrap().to_owned()
    }

    /// What it tells besides the answer once a client asks `method`.
    pub(super) fn news(&self, method: &str) -> Vec<Value> {
        let mut steps = self.steps.iter();
        let step = steps.find(|step| step.asked["method"] == method).unwrap();
        let is_news = |said: &&Value| said.get("method").is_some();
        step.said.iter().filter(is_news).cloned().collect()
    }

    /// Everything in it, a value a line.
    pub(super) fn lines(&self) -> impl Iterator<Item = &Value> {
        self.steps
            .iter()
            .flat_map(|step| std::iter::once(&step.asked).chain(&step.said))
    }

    /// The image it sent.
    pub(super) fn image(&self) -> Vec<u8> {
        let mut asked = self.steps.iter().map(|step| &step.asked);
        let image = asked.find(|asked| asked["type"] == "store_image").unwrap();
        STANDARD.decode(image["data"].as_str().unwrap()).unwrap()
    }

    fn answer(&mut self, line: &Value, played: &mut Played) -> Vec<Value> {
        let is_next = self
            .steps
            .front()
            .is_some_and(|step| kind(&step.asked) == kind(line));
        let refused = self.refused.take_if(|step| kind(&step.asked) == kind(line));
        let step = if is_next {
            self.steps.pop_front()
        } else {
            refused
        };
        let Some(step) = step else {
            return self.answer_by_itself(line, played);
        };
        let is_refusal = step.said.iter().any(|said| said.get("error").is_some());
        self.refused = is_refusal.then(|| step.clone());
        let Step { asked, said } = step;
        if let Some(at) = lacks(&asked, line, "") {
            let kind = kind(line);
            played
                .amiss
                .push(format!("{kind}: not as recorded at {at}"));
        }
        for field in ["id", "requestId"] {
            if let (Some(recorded), Some(own)) = (asked.get(field), line.get(field)) {
                self.ids.insert(recorded.to_string(), own.clone());
            }
        }
        if let Some(folder) = line.pointer("/params/cwd") {
            self.folder = Some(folder.clone());
        }
        let opened_with = |said: &Value| said.pointer("/result/initialTurnsPage/data").cloned();
        if let (Some(turns), Some(opened)) = (&mut self.turns, said.iter().find_map(opened_with)) {
            *turns = opened;
        }
        said.into_iter()
            .map(|said| self.in_own_folder(self.with_own_ids(said)))
            .collect()
    }

    /// What the runner asks to be sure of the newest turns, that nothing else runs, which nothing
    /// does, and which skills its folder has, which is none.
    fn answer_by_itself(&self, line: &Value, played: &mut Played) -> Vec<Value> {
        let result = match kind(line).as_str() {
            "tidy" => return Vec::new(),
            "thread/turns/list" => match &self.turns {
                Some(turns) => json!({ "data": turns, "nextCursor": null }),
                None => return Vec::new(),
            },
            "thread/list" | "thread/backgroundTerminals/list" => {
                json!({ "data": [], "nextCursor": null })
            }
            "thread/backgroundTerminals/clean" => json!({}),
            "skills/list" => {
                let folders = line["params"]["cwds"].as_array().unwrap().iter();
                let none = |cwd: &Value| json!({ "cwd": cwd, "skills": [], "errors": [] });
                json!({ "data": folders.map(none).collect::<Vec<_>>() })
            }
            kind => {
                played.amiss.push(format!("{kind}: not in the recording"));
                let error = json!({ "code": -32600, "message": "not in the recording" });
                return vec![json!({ "id": line["id"], "error": error })];
            }
        };
        vec![json!({ "id": line["id"], "result": result })]
    }

    fn with_own_ids(&self, mut said: Value) -> Value {
        let field = if said.get("requestId").is_some() {
            "requestId"
        } else {
            "id"
        };
        let is_answer = said.get("method").is_none() && said.get("type").is_none();
        if (is_answer || field == "requestId")
            && let Some(own) = self.ids.get(&said[field].to_string())
        {
            said[field] = own.clone();
        }
        said
    }

    /// The server opens a conversation where it is asked to, and says so.
    fn in_own_folder(&self, mut said: Value) -> Value {
        for at in ["/result/cwd", "/result/thread/cwd"] {
            if let (Some(folder), Some(cwd)) = (&self.folder, said.pointer_mut(at)) {
                cwd.clone_from(folder);
            }
        }
        said
    }
}

fn kind(line: &Value) -> String {
    let word = line.get("type").or_else(|| line.get("method"));
    match word.and_then(Value::as_str) {
        Some(word) => word.to_owned(),
        None => format!("the answer to {}", line["id"]),
    }
}

/// Where in `recorded` something stands that `line` has otherwise or not at all, but for what is
/// the client's own.
fn lacks(recorded: &Value, line: &Value, at: &str) -> Option<String> {
    let is_own = [
        "/id",
        "/requestId",
        "/cwd",
        "/params/cwd",
        "/images",
        "/version",
    ]
    .contains(&at);
    match (recorded, line) {
        _ if is_own => None,
        (Value::Object(recorded), Value::Object(line)) => {
            recorded.iter().find_map(|(name, value)| {
                let said = line.get(name).unwrap_or(&Value::Null);
                lacks(value, said, &format!("{at}/{name}"))
            })
        }
        _ => (recorded != line).then(|| at.to_owned()),
    }
}

/// What came of playing one.
#[derive(Debug, Default)]
pub(super) struct Played {
    pub(super) init: Value,
    /// Every line the runner wrote after `init`, in order.
    pub(super) written: Vec<Value>,
    amiss: Vec<String>,
    /// What of the recording the runner never asked.
    left: Vec<String>,
    /// How the runner let the relay go; none for one that broke.
    pub(super) let_go: Option<LetGo>,
}

impl Played {
    /// The runner asked for all of the recording, with everything the recording's client said.
    pub(super) fn checked(self) -> Self {
        assert_eq!(self.amiss, Vec::<String>::new());
        assert_eq!(self.left, Vec::<String>::new());
        self
    }

    pub(super) fn kinds(&self) -> Vec<String> {
        self.written.iter().map(kind).collect()
    }

    /// The same, but for what it only looked up.
    pub(super) fn deeds(&self) -> Vec<String> {
        let mut kinds = self.kinds();
        kinds.retain(|kind| !kind.ends_with("/list"));
        kinds
    }

    /// How often the server was given a message with these words.
    pub(super) fn times_given(&self, words: &str) -> usize {
        let given = |line: &&Value| line["params"]["input"].to_string().contains(words);
        self.written.iter().filter(given).count()
    }
}

/// Plays the relay until the runner lets it go, or the recording breaks off.
pub(super) async fn play(mut relay: FakeRelay, mut recording: Recording) -> Played {
    let mut played = begin(&mut relay, &mut recording).await;
    while !(recording.does_break && recording.steps.is_empty()) {
        if let Err(let_go) = go_on(&mut relay, &mut recording, &mut played).await {
            played.let_go = Some(let_go);
            break;
        }
    }
    played.left = recording
        .steps
        .iter()
        .map(|step| kind(&step.asked))
        .collect();
    if played.let_go.is_none() {
        sleep(MOMENT).await;
    }
    relay.end();
    played
}

/// Plays the relay until the runner asked for all of the recording, and hands it back.
pub(super) async fn play_out(mut relay: FakeRelay, mut recording: Recording) -> FakeRelay {
    let mut played = begin(&mut relay, &mut recording).await;
    while !recording.steps.is_empty() {
        let went = go_on(&mut relay, &mut recording, &mut played).await;
        went.expect("the relay is let go too soon");
    }
    played.checked();
    relay
}

async fn begin(relay: &mut FakeRelay, recording: &mut Recording) -> Played {
    let init = relay.begin().await;
    let mut played = Played::default();
    let said = recording.answer(&init, &mut played);
    played.init = init;
    relay.say(&said);
    played
}

async fn go_on(
    relay: &mut FakeRelay,
    recording: &mut Recording,
    played: &mut Played,
) -> Result<(), LetGo> {
    let line = relay.next().await?;
    let said = recording.answer(&line, played);
    let is_answer = |said: &Value| said.get("method").is_none();
    let answered = said.iter().rposition(is_answer).map_or(0, |at| at + 1);
    let (answer, news) = said.split_at(answered);
    if !answer.is_empty() {
        relay.say(answer);
    }
    if !news.is_empty() {
        sleep(recording.pause).await;
        relay.say(news);
    }
    played.written.push(line);
    Ok(())
}
