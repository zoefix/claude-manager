//! A conversation and its sub-session with another agent, on scripted runners that the service
//! follows as it does the daemon's own: what one hands the other and what comes back, both ways;
//! that the two stop after ten with nothing from the person, or once one is near its limits; and
//! that two with the same agent read what they always did.

mod closing;
mod opening;
mod switching;

use std::sync::atomic::{AtomicU32, Ordering};

use async_trait::async_trait;
use cm_chat::translate::SubSessionOutcome;
use cm_chat::wire::Decision;
use cm_chat_proto::{
    CardAsk, CardState, ChatItem, ChatOpened, ChatRef, QuestionAnswer, SubSessionRefusal,
    ViewerKind,
};
use cm_model::Provider::{self, Claude, Codex};
use cm_proto::{ClaudeEngine, ViewerPlace};
use pretty_assertions::assert_eq;

use super::*;
use crate::chat::sub_sessions::calls::Answered;
use crate::chat::sub_sessions::exchanges::{self, Fate};
use crate::chat::{Archive, Location, OwnedStart, RecentPage, RecordPlace, Sharing};

/// Longer than anything here takes, also on a busy computer.
const PATIENCE: Duration = Duration::from_secs(30);
/// Long enough for what waits to be handed over, were it to be.
const A_WHILE: Duration = Duration::from_millis(1600);
const OTHER_CHILD: &str = "2f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";
/// Where a conversation is opened, as this computer names it.
const FOLDER: &str = "/work/app";
/// When an agent near its limits has room again.
const ROOM_AGAIN: &str = "2026-12-26T00:00:00Z";

/// An account that has these agents.
struct Has {
    agents: Vec<Provider>,
    /// Those that have nearly used up their limits.
    near_limits: Arc<Mutex<Vec<Provider>>>,
}

#[async_trait]
impl Archive for Has {
    async fn recent(
        &self,
        _: Option<cm_proto::chat::InstanceId>,
        _: Option<&str>,
        _: Option<u32>,
    ) -> Result<RecentPage, ApiError> {
        Ok(RecentPage::default())
    }
    async fn locate(&self, _: &ChatRef) -> Result<Location, ApiError> {
        Ok(Location::Nowhere)
    }
    async fn providers(&self, _: InstanceId) -> Vec<Provider> {
        self.agents.clone()
    }
    fn near_limit(
        &self,
        _: InstanceId,
        provider: Provider,
        _: Option<ClaudeEngine>,
    ) -> Option<NearLimit> {
        let is_near = self.near_limits.lock().expect("whole").contains(&provider);
        is_near.then(|| NearLimit {
            resets_at: ROOM_AGAIN.parse().ok(),
        })
    }
    async fn start_folder(&self, _: InstanceId, folder: &str) -> Result<String, ApiError> {
        Ok(folder.to_owned())
    }
    async fn sharing(&self, _: &str) -> Result<Sharing, ApiError> {
        Ok(Sharing::default())
    }
    async fn record_place(&self, _: InstanceId, _: &str) -> Result<Option<RecordPlace>, ApiError> {
        Ok(None)
    }
    async fn is_open_in(&self, _: InstanceId, _: &str) -> Result<bool, ApiError> {
        Ok(false)
    }
}

async fn until<T>(what: &str, mut found: impl FnMut() -> Option<T>) -> T {
    let looks = async {
        loop {
            if let Some(found) = found() {
                return found;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    let found = tokio::time::timeout(PATIENCE, looks).await;
    found.unwrap_or_else(|_| panic!("{what} in time"))
}

fn event(raw: Value) -> Value {
    json!({"type": "event", "event": raw})
}

fn user(text: &str) -> Value {
    event(json!({"kind": "user", "text": text, "origin": "composer", "images": 0}))
}

/// One of the two, and what its agent says.
struct Side {
    live: Arc<Live>,
    script: ScriptedConversation,
    /// How many turns it took.
    turns: AtomicU32,
}

impl Side {
    fn starts_a_turn(&self) {
        let turn = self.turns.fetch_add(1, Ordering::Relaxed) + 1;
        let start = json!({"kind": "turn_start", "turn": format!("t{turn}")});
        self.script.line(event(start));
    }

    fn ends_its_turn(&self, reply: &str) {
        let nth = self.turns.load(Ordering::Relaxed);
        let (turn, block) = (format!("t{nth}"), format!("b{nth}"));
        self.script.lines([
            event(json!({"kind": "text", "turn": turn, "block": block, "text": reply})),
            event(json!({"kind": "turn_end", "turn": turn, "reason": "end_turn", "detail": ""})),
        ]);
    }

    /// The person writes `text` here, and the agent works on it.
    async fn is_told_by_the_person(&self, rules: &SubSessions, text: &str) {
        self.starts_a_turn();
        self.script.line(user(text));
        let host = &self.live.host.id;
        let is_seen = || rules.lock().consent.is_persons(host).then_some(());
        until("the person's message", is_seen).await;
    }

    /// Takes the message that holds `words` once it is handed over, and starts to work on it:
    /// the whole of it.
    async fn takes(&self, words: &str) -> String {
        let handed = || {
            let fills = self.script.sent("fill_prompt").into_iter().rev();
            let mut texts = fills.filter_map(|fill| {
                let text = fill["text"].as_str()?.to_owned();
                text.contains(words).then_some((fill, text))
            });
            texts.next()
        };
        let (fill, text) = until(words, handed).await;
        let enters = || {
            let typed = self.script.typed();
            typed.iter().filter(|typed| typed.contains("\\r")).count()
        };
        let before = enters();
        self.script.line(event(json!({
            "kind": "prompt_filled", "requestId": fill["requestId"], "isFilled": true,
            "refusal": null,
        })));
        until("Enter", || (enters() > before).then_some(())).await;
        let text = text.trim().to_owned();
        self.script.line(user(&text));
        self.starts_a_turn();
        text
    }

    /// The cards of the daemon's own in it.
    async fn own_cards(&self) -> Vec<ChatItem> {
        let open = OpenChat {
            chat: self.live.chat(),
            epoch: None,
            after: None,
        };
        let opened = self.live.runner.open(open).await.expect("it runs").opened;
        let ChatOpened::Snapshot(snapshot) = opened else {
            panic!("all of it");
        };
        let items = snapshot.items.into_iter();
        items.filter(|item| item.id.starts_with("own-")).collect()
    }
}

fn state_of(item: &ChatItem) -> &CardState {
    match &item.body {
        ItemBody::Card(card) => &card.state,
        other => panic!("no card: {other:?}"),
    }
}

/// What there is to tell the model.
fn names_in(answered: &Answered) -> Vec<&str> {
    let mut names: Vec<&str> = answered.answers.keys().map(String::as_str).collect();
    names.sort_unstable();
    names
}

struct World {
    dir: tempfile::TempDir,
    service: Arc<ChatService>,
    runners: ScriptedRunners,
    account: InstanceId,
    /// Where the person's conversations are opened.
    folder: &'static str,
    near_limits: Arc<Mutex<Vec<Provider>>>,
}

/// What asks for a sub-session, with `agent` where one is named.
fn asks_for_one(agent: Option<Provider>) -> Value {
    let mut input = json!({"title": "Login", "prompt": "Fix the login page",
        "context": "The tests are in web/", "worktree": false, "folder": null, "isAsked": true});
    if let Some(agent) = agent {
        input["agent"] = json!(agent.as_str());
    }
    input
}

impl World {
    fn with(agents: &[Provider]) -> Self {
        let dir = tempfile::tempdir().expect("a folder");
        Self::on(dir, InstanceId::generate(), agents)
    }

    /// The daemon as it comes up on what is kept in `dir`.
    fn on(dir: tempfile::TempDir, account: InstanceId, agents: &[Provider]) -> Self {
        let (_, preferences) = watch::channel(Preferences::default());
        let hosts = ChatHosts::new(
            &dir.path().join("data"),
            &dir.path().join("run"),
            EventBus::new(),
            preferences,
            Duration::from_secs(60),
        );
        let near_limits = Arc::<Mutex<Vec<Provider>>>::default();
        let archive = Has {
            agents: agents.to_vec(),
            near_limits: Arc::clone(&near_limits),
        };
        let service = ChatService::new(Surroundings {
            hosts,
            accounts: Arc::new(|_| true),
            archive: Arc::new(archive),
            engines: Arc::new(Memory::default()),
        });
        let runners = ScriptedRunners::default();
        service.use_starter(Arc::new(runners.clone()));
        Self {
            dir,
            service,
            runners,
            account,
            folder: FOLDER,
            near_limits,
        }
    }

    fn rules(&self) -> &SubSessions {
        &self.service.sub_sessions
    }

    /// These agents, and no others, have nearly used up their limits.
    fn little_is_left_to(&self, agents: &[Provider]) {
        *self.near_limits.lock().expect("whole") = agents.to_vec();
    }

    /// `live` gets going; a new one with Codex has its id from its server.
    fn up(&self, live: Arc<Live>, session: &str) -> Side {
        let script = self.runners.conversation(&live.host.id);
        let script = script.expect("its script");
        if live.is_stand_in(&live.chat()) {
            script.named(session);
        }
        script.lines(ready_and_hello());
        let turns = AtomicU32::new(0);
        Side {
            live,
            script,
            turns,
        }
    }

    async fn open(&self, provider: Provider, session: &str, parent: Option<&str>) -> Side {
        let live = self.runs(provider, started(session), parent).await;
        self.up(live, session)
    }

    /// A sub-session of [`PARENT`]'s, taken up again from the list.
    async fn opens_again(&self, provider: Provider, session: &str) -> Side {
        let live = self.runs(provider, resumed(session), Some(PARENT)).await;
        self.up(live, session)
    }

    /// The conversation of `side` ends, and nothing of it runs any more.
    async fn puts_away(&self, side: &Side) {
        self.service.end_and_remove(&side.live).await;
        let is_gone = || (!self.service.runs_in(&side.live.host.id)).then_some(());
        until("its end", is_gone).await;
    }

    /// One that the rules follow already: a script says at once what a program takes its time for.
    async fn runs(
        &self,
        provider: Provider,
        start: LaunchStart,
        parent: Option<&str>,
    ) -> Arc<Live> {
        let choice = LaunchChoice {
            provider,
            ..LaunchChoice::default()
        };
        let mut config = RunnerConfig::new(start, choice);
        config.parent = parent.map(str::to_owned);
        let start = OwnedStart {
            instance: self.account,
            folder: self.folder.to_owned(),
            record: ChatRecord(json!({})),
            config,
        };
        let live = self.service.start_owned(start).await.expect("it starts");
        let host = &live.host.id;
        let is_followed = || {
            let state = self.rules().lock();
            state.followed.contains_key(host).then_some(())
        };
        until("the rules", is_followed).await;
        live
    }

    /// `parent` starts a sub-session, with `agent` where one is named: what it is told, and the
    /// sub-session.
    async fn starts(&self, parent: &Side, agent: Option<Provider>) -> (Answered, Side) {
        let gets_going = |live| self.up(live, CHILD);
        self.starts_one(parent, agent, gets_going).await
    }

    /// The same, where the sub-session comes up as `comes_up` says.
    async fn starts_one<T>(
        &self,
        parent: &Side,
        agent: Option<Provider>,
        comes_up: impl FnOnce(Arc<Live>) -> T,
    ) -> (Answered, T) {
        self.starts_from(parent, asks_for_one(agent), comes_up)
            .await
    }

    /// The same, asked for with `input`.
    async fn starts_from<T>(
        &self,
        parent: &Side,
        input: Value,
        comes_up: impl FnOnce(Arc<Live>) -> T,
    ) -> (Answered, T) {
        let kind = AppRequestKind::StartSession;
        let asked = self.rules().call(&parent.live, "c-1", kind, Some(input));
        let session = parent.live.chat().session;
        let of_parent =
            |live: &Arc<Live>| live.runner.status().borrow().parent.as_ref() == Some(&session);
        let gets_going = async {
            let found = || self.service.lives().into_iter().find(of_parent);
            comes_up(until("a sub-session", found).await)
        };
        let (answered, child) = tokio::join!(asked, gets_going);
        (answered.expect("an answer"), child)
    }

    async fn sends(&self, parent: &Side, id: &str, child: &str, message: &str) -> Answered {
        let input = json!({"session": child, "message": message});
        let kind = AppRequestKind::SessionMessage;
        let asked = self.rules().call(&parent.live, id, kind, Some(input));
        asked.await.expect("an answer")
    }

    /// `text` goes from `parent` to `child`.
    fn goes(&self, parent: &Side, child: &Side, text: &str) -> Fate {
        let status = child.live.runner.status().borrow().clone();
        exchanges::send(
            self.rules(),
            &parent.live,
            &child.live,
            &status,
            text.to_owned(),
        )
    }

    /// `child` ended a turn with `reply`.
    fn reports(&self, child: &Side, reply: &str) {
        let status = child.live.runner.status().borrow().clone();
        let report = Report {
            id: family::sub_session_id(&status),
            title: "Login".to_owned(),
            outcome: TurnOutcome::Answer,
            reply: reply.to_owned(),
            switch: None,
            agent: None,
        };
        delivery::post_to_parent(self.rules(), &child.live, &status, report);
    }

    /// What waits to go into `side`, which none of it did yet.
    fn waiting(&self, side: &Side) -> Vec<Parcel> {
        let state = self.rules().lock();
        let outbox = state.outboxes.get(&side.live.host.id);
        outbox.map_or_else(Vec::new, |outbox| outbox.parcels.clone())
    }

    /// All that waits went in.
    fn all_went_in(&self, side: &Side) {
        delivery::change(self.rules(), &side.live, |parcels| {
            parcels.clear();
            true
        });
    }

    /// The two went back and forth ten times, both busy with something else since.
    async fn after_ten(&self, parent: &Side, child: &Side) {
        for side in [parent, child] {
            side.starts_a_turn();
            let is_busy = || {
                let status = side.live.runner.status().borrow().clone();
                (status.agent_state() == cm_chat_proto::ConversationState::Replying).then_some(())
            };
            until("a turn", is_busy).await;
        }
        for nth in 1..=5 {
            assert_eq!(
                self.goes(parent, child, &format!("question {nth}")),
                Fate::Sent
            );
            self.reports(child, &format!("answer {nth}"));
            assert_eq!(self.waiting(parent).len(), 1, "answer {nth} is on its way");
            self.all_went_in(parent);
            self.all_went_in(child);
        }
    }

    /// The card that waits in `side`.
    async fn card_in(&self, side: &Side) -> ChatItem {
        let deadline = tokio::time::Instant::now() + PATIENCE;
        loop {
            let mut waiting = side.own_cards().await.into_iter();
            if let Some(item) = waiting.find(|item| *state_of(item) == CardState::Pending) {
                return item;
            }
            assert!(tokio::time::Instant::now() < deadline, "a card in time");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    /// The person presses `label` on `card`, or writes `words` instead.
    async fn presses(
        &self,
        side: &Side,
        card: &str,
        label: Option<&str>,
        words: Option<&str>,
    ) -> Result<ChatCommandResult, ApiError> {
        let answer = CardAnswer::Question {
            answers: vec![QuestionAnswer {
                labels: label.map(str::to_owned).into_iter().collect(),
                other: words.map(str::to_owned),
            }],
            is_skipped: false,
        };
        self.answers(side, card, answer).await
    }

    /// The person answers `card` with `answer`.
    async fn answers(
        &self,
        side: &Side,
        card: &str,
        answer: CardAnswer,
    ) -> Result<ChatCommandResult, ApiError> {
        let viewer = Viewer::window("main", ViewerPlace::Tab, 1, Vec::new());
        let command = ChatCommand {
            chat: side.live.chat(),
            key: "k1".to_owned(),
            action: ChatAction::Answer {
                card: card.to_owned(),
                answer,
            },
            viewer: None,
        };
        let answered = self.rules().answer(&side.live, &viewer, &command).await;
        answered.expect("a card of these rules")
    }
}

/// Each hands the other a task, hears what came of it, and asks once more.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_hands_the_other_a_task_hears_what_came_of_it_and_asks_again() {
    for (own, other) in [(Codex, Claude), (Claude, Codex)] {
        let world = World::with(&[Claude, Codex]);
        let parent = world.open(own, PARENT, None).await;
        let ask = "Hand the login page to the other one";
        parent.is_told_by_the_person(world.rules(), ask).await;

        let (told, child) = world.starts(&parent, Some(other)).await;
        assert_eq!(told.decision, Decision::Allow, "{told:?}");
        assert_eq!(told.answers["outcome"], "started");
        assert_eq!(told.answers["agent"], other.name());
        assert_eq!(child.live.host.provider, other);
        let id = told.answers["id"].as_str().expect("an id").to_owned();
        assert!(!child.live.is_stand_in(&ChatRef {
            session: id.clone(),
            ..child.live.chat()
        }));
        let brief = child.takes("Fix the login page").await;
        assert!(
            brief.contains(&format!("which is with {}.", own.name())),
            "{brief}"
        );
        parent.ends_its_turn("It is on its way.");

        child.ends_its_turn("The login page works again.");
        let report = parent.takes("[Sub-session update]").await;
        let said = format!(
            "\"Login\" (id {id}), with {}, finished a turn. Its last reply:\n> The login page \
             works again.",
            other.name()
        );
        assert!(report.contains(&said), "{report}");

        let sent = world.sends(&parent, "c-2", &id, "And the logout?").await;
        assert_eq!(sent.decision, Decision::Allow, "{sent:?}");
        parent.ends_its_turn("I asked again.");
        let asked = child.takes("And the logout?").await;
        let head = format!(
            "[Message from the {} conversation that started this one, ",
            own.name()
        );
        assert!(asked.starts_with(&head), "{asked}");
        child.ends_its_turn("That works too.");
        let report = parent.takes("That works too.").await;
        assert!(report.starts_with("[Sub-session update]"), "{report}");
        let is_persons = world
            .rules()
            .lock()
            .consent
            .is_persons(&parent.live.host.id);
        assert!(!is_persons, "a report is not the person's word");
    }
}

/// Claude Code asks in its terminal whether to trust a folder it was never in. What started it is
/// told that it waits for the person, not that it works; once they answered, its task goes in.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_that_first_asks_the_person_to_trust_its_folder_is_told_to_wait_for_them() {
    let world = World::with(&[Claude, Codex]);
    let parent = world.open(Codex, PARENT, None).await;
    let ask = "Hand the login page to Claude";
    parent.is_told_by_the_person(world.rules(), ask).await;
    let asks = |live: Arc<Live>| {
        let script = world.runners.conversation(&live.host.id);
        let script = script.expect("its script");
        script.asks_trust(true);
        Side {
            live,
            script,
            turns: AtomicU32::new(0),
        }
    };
    let (told, child) = world.starts_one(&parent, Some(Claude), asks).await;
    assert!(child.script.tells_trust());
    assert_eq!(told.decision, Decision::Allow, "{told:?}");
    assert_eq!(told.answers["outcome"], "started");
    assert_eq!(told.answers["waits"], true);
    let status = child.live.runner.status().borrow().clone();
    assert_eq!(
        status.agent_state(),
        cm_chat_proto::ConversationState::NeedsAnswer
    );
    let listed = world
        .rules()
        .call(&parent.live, "c-2", AppRequestKind::Sessions, None);
    let listed = listed.await.expect("a list");
    let stands = listed.answers["sessions"][0]["status"].as_str();
    let stands = stands.expect("how it stands");
    assert!(stands.starts_with("waiting for the person"), "{stands}");
    assert!(child.script.sent("fill_prompt").is_empty());

    child.script.asks_trust(false);
    child.script.lines(ready_and_hello());
    child.takes("Fix the login page").await;
    parent.ends_its_turn("It waits for you.");
    child.ends_its_turn("The login page works again.");
    let report = parent.takes("The login page works again.").await;
    assert!(!report.contains("has not begun"), "told once: {report}");
}

/// One that took its time was told to have started: that it asks the person comes as a report,
/// once.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_that_asks_the_person_late_is_told_of_by_a_report() {
    let world = World::with(&[Claude, Codex]);
    let parent = world.open(Codex, PARENT, None).await;
    let live = world.runs(Claude, started(CHILD), Some(PARENT)).await;
    let script = world.runners.conversation(&live.host.id);
    let script = script.expect("its script");
    world.rules().lock().follow(&live).tells_wait = true;
    script.asks_trust(true);
    let report = parent.takes("has not begun").await;
    let said = "with Claude, waits for the person and has not begun: Claude Code asks in its \
                terminal whether to trust the folder.";
    assert!(report.contains(said), "{report}");
    script.asks_trust(false);
    script.asks_trust(true);
    tokio::time::sleep(A_WHILE).await;
    assert!(world.waiting(&parent).is_empty(), "told once");
}

/// What nobody can read holds it there as well: the person is to look, and nothing is made up.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_that_stays_in_its_terminal_is_told_of_by_a_report() {
    let world = World::with(&[Claude, Codex]);
    let parent = world.open(Codex, PARENT, None).await;
    let live = world.runs(Claude, started(CHILD), Some(PARENT)).await;
    let script = world.runners.conversation(&live.host.id);
    let script = script.expect("its script");
    world.rules().lock().follow(&live).tells_wait = true;
    script.stays_in_terminal();
    let report = parent.takes("has not begun").await;
    let said = "with Claude, has not begun and stays in its terminal, at something Claude \
                Manager cannot read.";
    assert!(report.contains(said), "{report}");
    assert!(!report.contains("trust"), "{report}");
}

/// With nobody of the person's in between, the eleventh waits for their word.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn after_ten_the_next_is_held_and_a_card_asks_the_person() {
    for (own, other) in [(Codex, Claude), (Claude, Codex)] {
        let world = World::with(&[Claude, Codex]);
        let parent = world.open(own, PARENT, None).await;
        let child = world.open(other, CHILD, Some(PARENT)).await;
        world.after_ten(&parent, &child).await;
        assert!(parent.own_cards().await.is_empty(), "ten may go");

        assert_eq!(world.goes(&parent, &child, "the eleventh"), Fate::Held);
        assert_eq!(world.goes(&parent, &child, "the twelfth"), Fate::Held);
        assert!(world.waiting(&child).is_empty());
        let card = world.card_in(&parent).await;
        assert_eq!(parent.own_cards().await.len(), 1, "one card for the two");
        let ItemBody::Card(shown) = &card.body else {
            panic!("{card:?}");
        };
        assert!(matches!(shown.ask, CardAsk::Question { .. }), "{shown:?}");
        assert!(child.own_cards().await.is_empty(), "asked where it began");
        let listed = world
            .rules()
            .call(&parent.live, "c-3", AppRequestKind::Sessions, None);
        let listed = listed.await.expect("a list");
        assert_eq!(
            listed.answers["sessions"][0]["status"],
            "waiting for the person, 2 queued"
        );

        let done = world.presses(&parent, &card.id, Some("继续"), None).await;
        assert_eq!(done, Ok(ChatCommandResult::Done));
        let sent = world.waiting(&child);
        let texts: Vec<&str> = sent
            .iter()
            .map(|parcel| match parcel {
                Parcel::Message { text } => text.as_str(),
                Parcel::Report { .. } => panic!("{sent:?}"),
            })
            .collect();
        assert_eq!(texts, ["the eleventh", "the twelfth"]);
        let settled = parent.own_cards().await.remove(0);
        let CardState::Answered { by, viewer, .. } = state_of(&settled) else {
            panic!("{settled:?}");
        };
        assert_eq!(*by, ViewerKind::Desktop);
        assert!(viewer.is_some());
        // The first answer counts.
        let late = world.presses(&parent, &card.id, Some("停在这里"), None);
        let late = late.await.expect("an answer");
        assert!(
            matches!(late, ChatCommandResult::AlreadyAnswered { .. }),
            "{late:?}"
        );

        // As often again, what was held counted, and then it stops once more.
        world.all_went_in(&child);
        for nth in 3..=10 {
            assert_eq!(world.goes(&parent, &child, &nth.to_string()), Fate::Sent);
        }
        assert_eq!(world.goes(&parent, &child, "one more"), Fate::Held);
        let next = world.card_in(&parent).await;
        assert_ne!(next.id, card.id);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_report_is_held_as_a_message_is_and_nothing_goes_once_the_person_said_stop() {
    let world = World::with(&[Claude, Codex]);
    let parent = world.open(Claude, PARENT, None).await;
    let child = world.open(Codex, CHILD, Some(PARENT)).await;
    let other = world.open(Codex, OTHER_CHILD, Some(PARENT)).await;
    world.after_ten(&parent, &child).await;
    world.reports(&child, "the eleventh");
    assert!(world.waiting(&parent).is_empty());
    let card = world.card_in(&parent).await;

    // Another of its sub-sessions is none of theirs.
    assert_eq!(world.goes(&parent, &other, "Hello"), Fate::Sent);
    world.reports(&other, "Hello yourself");
    assert_eq!(world.waiting(&parent).len(), 1);
    world.all_went_in(&parent);

    let done = world.presses(&parent, &card.id, Some("停在这里"), None);
    assert_eq!(done.await, Ok(ChatCommandResult::Done));
    assert_eq!(world.goes(&parent, &child, "Go on"), Fate::Stopped);
    let refused = world.sends(&parent, "c-4", CHILD, "Go on").await;
    assert_eq!(refused.decision, Decision::Deny);
    let why = refused.message.expect("why");
    assert!(why.starts_with("The person chose to stop here"), "{why}");
    tokio::time::sleep(A_WHILE).await;
    assert!(world.waiting(&parent).is_empty(), "the report stays held");

    // The person writes to the sub-session: both go on, from what was held.
    child
        .is_told_by_the_person(world.rules(), "Look at the tests first")
        .await;
    let is_let_go = || (world.waiting(&parent).len() == 1).then_some(());
    until("the report", is_let_go).await;
    assert_eq!(world.goes(&parent, &child, "Go on"), Fate::Sent);
}

/// What the person says in either starts the count anew, and an open card is no use any more.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_persons_own_words_in_either_let_them_go_on() {
    for is_in_parent in [true, false] {
        let world = World::with(&[Claude, Codex]);
        let parent = world.open(Codex, PARENT, None).await;
        let child = world.open(Claude, CHILD, Some(PARENT)).await;
        world.after_ten(&parent, &child).await;
        assert_eq!(world.goes(&parent, &child, "the eleventh"), Fate::Held);
        let card = world.card_in(&parent).await;
        let side = if is_in_parent { &parent } else { &child };
        let said = "Do the tests as well";
        side.is_told_by_the_person(world.rules(), said).await;
        let is_let_go = || (world.waiting(&child).len() == 1).then_some(());
        until("the eleventh", is_let_go).await;
        let late = world.presses(&parent, &card.id, Some("继续"), None);
        let late = late.await.expect("an answer");
        assert!(
            matches!(late, ChatCommandResult::AlreadyAnswered { .. }),
            "{late:?}"
        );
        assert_eq!(world.waiting(&child).len(), 1, "it went in once");
        for nth in 2..=10 {
            assert_eq!(world.goes(&parent, &child, &nth.to_string()), Fate::Sent);
        }
        assert_eq!(world.goes(&parent, &child, "one more"), Fate::Held);
    }
}

/// Their own words for the card are the person's: they go in, and the two go on.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn words_written_on_the_card_go_to_the_conversation_it_is_in() {
    let world = World::with(&[Claude, Codex]);
    let parent = world.open(Claude, PARENT, None).await;
    let child = world.open(Codex, CHILD, Some(PARENT)).await;
    world.after_ten(&parent, &child).await;
    assert_eq!(world.goes(&parent, &child, "the eleventh"), Fate::Held);
    let card = world.card_in(&parent).await;
    parent.ends_its_turn("I wait.");
    let done = world.presses(&parent, &card.id, None, Some("Only the tests, please."));
    assert_eq!(done.await, Ok(ChatCommandResult::Done));
    assert_eq!(world.waiting(&child).len(), 1);
    let said = parent.takes("Only the tests, please.").await;
    assert_eq!(said, "Only the tests, please.");
}

/// The daemon comes up again: the card waits as it did, and so does what it is about.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_restart_keeps_the_count_what_was_held_and_the_card() {
    let world = World::with(&[Claude, Codex]);
    let parent = world.open(Claude, PARENT, None).await;
    let child = world.open(Codex, CHILD, Some(PARENT)).await;
    world.after_ten(&parent, &child).await;
    assert_eq!(world.goes(&parent, &child, "the eleventh"), Fate::Held);
    let card = world.card_in(&parent).await;
    let folder = world.dir.path().join("data/sub_sessions/exchanges");
    let kept = pairs::load(&folder, PARENT);
    assert_eq!(kept.len(), 1, "{kept:?}");
    assert_eq!((kept[CHILD].count, kept[CHILD].held.len()), (10, 1));

    // Nothing of it is in memory any more, and the new log knows no card.
    let World { dir, account, .. } = world;
    let world = World::on(dir, account, &[Claude, Codex]);
    let parent = world.runs(Claude, resumed(PARENT), None).await;
    let parent = world.up(parent, PARENT);
    let child = world.runs(Codex, resumed(CHILD), Some(PARENT)).await;
    let child = world.up(child, CHILD);
    child.starts_a_turn();
    let again = world.card_in(&parent).await;
    assert_eq!(again.id, card.id, "the same card");
    assert_eq!(world.goes(&parent, &child, "the twelfth"), Fate::Held);
    let done = world.presses(&parent, &card.id, Some("继续"), None);
    assert_eq!(done.await, Ok(ChatCommandResult::Done));
    assert_eq!(world.waiting(&child).len(), 2);
}

/// One near its limits is handed nothing, whoever asked: neither a start nor a message.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_near_its_limits_is_handed_nothing_until_it_has_room_again() {
    for (own, other) in [(Codex, Claude), (Claude, Codex)] {
        let world = World::with(&[Claude, Codex]);
        let parent = world.open(own, PARENT, None).await;
        let child = world.open(other, CHILD, Some(PARENT)).await;
        let ask = "Hand it to the other one";
        parent.is_told_by_the_person(world.rules(), ask).await;
        world.little_is_left_to(&[other]);
        let said = format!(
            "{} has nearly used up its limits in this account and has room again at {ROOM_AGAIN}.",
            other.name()
        );

        let refused = world.sends(&parent, "c-2", CHILD, "Do the login").await;
        assert_eq!(refused.decision, Decision::Deny);
        let why = refused.message.expect("why");
        assert!(why.starts_with(&said), "{why}");
        assert!(world.waiting(&child).is_empty());

        let kind = AppRequestKind::StartSession;
        let input = Some(asks_for_one(Some(other)));
        let refused = world.rules().call(&parent.live, "c-3", kind, input).await;
        let refused = refused.expect("an answer");
        assert_eq!(refused.decision, Decision::Deny);
        let why = refused.message.expect("why");
        assert!(why.starts_with(&said), "{why}");
        let card = SubSessionOutcome::of_label(&refused.label.expect("for its card"));
        let card = card.expect("what came of it");
        assert_eq!(card.refusal, Some(SubSessionRefusal::NearLimit));
        let until = card.resets_at.map(|at| at.to_string());
        assert_eq!(until.as_deref(), Some(ROOM_AGAIN));

        world.little_is_left_to(&[]);
        let sent = world.sends(&parent, "c-4", CHILD, "Do the login").await;
        assert_eq!(sent.decision, Decision::Allow, "{sent:?}");
        child.takes("Do the login").await;
    }
}

/// Near its own limits a conversation hears what comes back, and hands nothing on by itself: only
/// the person's own word spends what is left on that.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_near_its_own_limits_hands_on_what_the_person_asked_for_alone() {
    for (own, other) in [(Codex, Claude), (Claude, Codex)] {
        let world = World::with(&[Claude, Codex]);
        let parent = world.open(own, PARENT, None).await;
        let child = world.open(other, CHILD, Some(PARENT)).await;
        world.little_is_left_to(&[own]);
        let ask = "Hand it to the other one";
        parent.is_told_by_the_person(world.rules(), ask).await;
        let sent = world.sends(&parent, "c-2", CHILD, "Do the login").await;
        assert_eq!(sent.decision, Decision::Allow, "{sent:?}");
        parent.ends_its_turn("It is on its way.");
        child.takes("Do the login").await;
        child.ends_its_turn("The login page works again.");

        parent.takes("The login page works again.").await;
        let host = &parent.live.host.id;
        let is_its_own = || (!world.rules().lock().consent.is_persons(host)).then_some(());
        until("a turn the person did not begin", is_its_own).await;
        let refused = world.sends(&parent, "c-3", CHILD, "And the logout?").await;
        assert_eq!(refused.decision, Decision::Deny);
        let why = refused.message.expect("why");
        let said = format!(
            "{}, which this conversation is with, has nearly used up its limits in this account \
             and has room again at {ROOM_AGAIN}. The message was not sent.",
            own.name()
        );
        assert!(why.starts_with(&said), "{why}");
        assert!(world.waiting(&child).is_empty());

        world.little_is_left_to(&[]);
        let sent = world.sends(&parent, "c-4", CHILD, "And the logout?").await;
        assert_eq!(sent.decision, Decision::Allow, "{sent:?}");
    }
}

/// Claude and Claude: every word as it was before there was another agent, and nothing counted.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn two_with_the_same_agent_read_what_they_always_did_and_are_never_stopped() {
    for agents in [&[Claude][..], &[Claude, Codex]] {
        let world = World::with(agents);
        let parent = world.open(Claude, PARENT, None).await;
        let ask = "Start one for the login page";
        parent.is_told_by_the_person(world.rules(), ask).await;
        let (told, child) = world.starts(&parent, None).await;
        assert!(!child.script.tells_trust());
        let told_of = ["folder", "id", "outcome", "title", "worktree"];
        assert_eq!(names_in(&told), told_of);
        assert_eq!(told.message, None);
        let id = child.live.chat().session;
        assert_eq!(told.answers["id"], json!(id));
        let brief = child.takes("Fix the login page").await;
        let title = family::title_of(&parent.live, &parent.live.runner.status().borrow().clone());
        assert_eq!(
            brief,
            format!(
                "Login\n\nFix the login page\n\n---\n\nBackground from the conversation that \
                 started this one:\n\nThe tests are in web/\n\n---\n\n(Claude Manager: this is a \
                 sub-session started from the conversation \"{title}\". Each time you finish a \
                 turn, your last reply is passed back to that conversation, so end with a short \
                 summary of what you did and found.)"
            )
        );
        parent.ends_its_turn("It is on its way.");
        child.ends_its_turn("The login page works again.");
        let report = parent.takes("[Sub-session update]").await;
        assert_eq!(
            report,
            format!(
                "[Sub-session update]\n\n\"Login\" (id {id}) finished a turn. Its last \
                 reply:\n> The login page works again."
            )
        );
        for nth in 0..10 {
            let sent = world
                .sends(&parent, &format!("m-{nth}"), &id, "Go on")
                .await;
            assert_eq!(sent.decision, Decision::Allow, "{sent:?}");
            assert_eq!(names_in(&sent), ["id", "outcome", "title"]);
        }
        let last = world.sends(&parent, "m-10", &id, "Go on").await;
        assert_eq!(
            last.message.as_deref(),
            Some(
                "That sub-session has had many messages lately; ask the person before sending \
                 more."
            )
        );
        assert!(parent.own_cards().await.is_empty());
        let kept = world.dir.path().join("data/sub_sessions/exchanges");
        assert!(!kept.exists(), "nothing is counted between the two");
    }
}
