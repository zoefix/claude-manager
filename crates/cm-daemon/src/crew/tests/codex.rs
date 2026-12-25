//! An account's Codex as one of the crew's workers, beside the Claude of the same account.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use cm_model::{InstanceId, Provider};
use cm_proto::{
    AnswerCrewTask, ApiError, CodexModels, CodexQuota, CodexQuotaWindow, CodexSetup, CodexSignIn,
    CodexStatus, CodexWindowKind, CrewGoalState, CrewProblem, CrewQuestionKind, CrewSpeaker,
    CrewTaskState, CrewWaitReason, CrewWorker, CrewWorkerState, Event, NewCrewMember,
    NewCrewProject, Notice, NoticeCode, StartCrewGoal, TeamMemberRef, TeamQuotaReading,
    TeamQuotaSource, TeamQuotaWindow,
};
use jiff::{SignedDuration, Timestamp};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};
use tokio::sync::broadcast;
use tokio::time::Instant;

use super::{Fixture, card, fixture, setup};
use crate::codex::{CodexAccounts, NoCodex};
use crate::crew::engine::{End, Output};
use crate::crew::lead_port::{CrewForLead, LeadUpdate, LeadUsage};
use crate::crew::{Crew, Repos, Setup};

pub(super) fn later(minutes: i64) -> Timestamp {
    Timestamp::now() + SignedDuration::from_mins(minutes)
}

pub(super) fn signed_in() -> CodexSignIn {
    CodexSignIn::SignedIn {
        email: Some("me@example.com".into()),
        plan: None,
        is_key: false,
    }
}

/// The accounts' Codex, each as the test says it stands.
pub(super) struct Codexes {
    none: NoCodex,
    sign_ins: Mutex<HashMap<InstanceId, CodexSignIn>>,
    quotas: Mutex<HashMap<InstanceId, CodexQuota>>,
    /// Whose quota the crew said that it needs.
    needed: Mutex<HashSet<InstanceId>>,
    /// Whose sign-in the crew had read again.
    doubted: Mutex<Vec<InstanceId>>,
    changes: broadcast::Sender<InstanceId>,
}

impl Codexes {
    /// The crew goes on with them. Lucky has both now, with somebody signed in to its Codex,
    /// which 「Back」 is.
    pub(super) async fn of(fixture: &mut Fixture) -> Arc<Self> {
        let account = fixture.other;
        let codexes = Arc::new(Self {
            none: NoCodex::default(),
            sign_ins: Mutex::new(HashMap::from([(account, signed_in())])),
            quotas: Mutex::default(),
            needed: Mutex::default(),
            doubted: Mutex::default(),
            changes: broadcast::channel(16).0,
        });
        fixture
            .store
            .call(move |store| store.set_has_codex(account, true, Timestamp::now()))
            .await
            .unwrap();
        codexes.serve(fixture).await;
        fixture.add("Back", TeamMemberRef::Codex(account), 1).await;
        codexes
    }

    /// A new daemon's crew goes on with them.
    pub(super) async fn serve(self: &Arc<Self>, fixture: &mut Fixture) {
        let setup = Setup {
            codex: Arc::clone(self) as Arc<dyn CodexAccounts>,
            ..setup(
                &fixture.root,
                &fixture.store,
                &fixture.events,
                &fixture.linux,
            )
        };
        fixture.team = Arc::clone(&setup.team);
        let repos = Arc::clone(&fixture.places) as Arc<dyn Repos>;
        fixture.go_on(Crew::with_repos(setup, repos)).await;
    }

    pub(super) fn sign(&self, account: InstanceId, sign_in: CodexSignIn) {
        self.sign_ins.lock().unwrap().insert(account, sign_in);
        let _ = self.changes.send(account);
    }

    /// Whose quota the crew said that it needs since this was last asked.
    pub(super) fn needed(&self) -> HashSet<InstanceId> {
        std::mem::take(&mut *self.needed.lock().unwrap())
    }

    /// Its five hours are used so far, and start afresh in an hour.
    pub(super) fn uses(&self, account: InstanceId, percent: u8) {
        self.used(account, percent, later(60), Timestamp::now());
    }

    /// The same as read at `read_at`, starting afresh at `resets_at`.
    pub(super) fn used(
        &self,
        account: InstanceId,
        percent: u8,
        resets_at: Timestamp,
        read_at: Timestamp,
    ) {
        let quota = CodexQuota {
            windows: vec![CodexQuotaWindow {
                kind: CodexWindowKind::FiveHour,
                percent,
                resets_at: Some(resets_at),
                minutes: Some(300),
            }],
            is_reached: percent >= 100,
            is_workspace_limit: false,
            plan: None,
            read_at: Some(read_at),
        };
        self.quotas.lock().unwrap().insert(account, quota);
        let _ = self.changes.send(account);
    }
}

#[async_trait]
impl CodexAccounts for Codexes {
    fn status(&self, account: InstanceId) -> Option<CodexStatus> {
        let sign_in = self.sign_ins.lock().unwrap().get(&account)?.clone();
        Some(CodexStatus {
            setup: CodexSetup::Ready,
            version: None,
            sign_in,
            signing_in: None,
        })
    }

    fn models(&self, account: InstanceId) -> CodexModels {
        self.none.models(account)
    }

    fn quota(&self, account: InstanceId) -> Option<CodexQuota> {
        self.quotas.lock().unwrap().get(&account).cloned()
    }

    fn need_quota(&self, account: InstanceId) {
        self.needed.lock().unwrap().insert(account);
    }

    fn changes(&self) -> broadcast::Receiver<InstanceId> {
        self.changes.subscribe()
    }

    async fn ready(&self, _: InstanceId) -> Result<(), ApiError> {
        Ok(())
    }

    async fn call(
        &self,
        account: InstanceId,
        method: &str,
        params: Value,
    ) -> Result<Value, ApiError> {
        self.none.call(account, method, params).await
    }

    fn heard(&self, account: InstanceId) -> broadcast::Receiver<Arc<Value>> {
        self.none.heard(account)
    }

    fn doubt_sign_in(&self, account: InstanceId) {
        self.doubted.lock().unwrap().push(account);
    }

    fn is_up(&self, _: InstanceId) -> bool {
        true
    }
}

pub(super) async fn worker(fixture: &Fixture, worker: &TeamMemberRef) -> CrewWorker {
    let workers = fixture.crew.workers().await.unwrap();
    let found = workers.into_iter().find(|shown| shown.worker == *worker);
    found.unwrap_or_else(|| panic!("no {worker:?}"))
}

/// The first notice of `code` since `events` was read.
fn told(events: &mut broadcast::Receiver<Event>, code: NoticeCode) -> Option<Notice> {
    std::iter::from_fn(|| events.try_recv().ok()).find_map(|event| match event {
        Event::Notice(notice) if notice.code == code => Some(notice),
        _ => None,
    })
}

fn param<'a>(notice: &'a Notice, key: &str) -> Option<&'a str> {
    notice.params.get(key).map(String::as_str)
}

#[tokio::test(start_paused = true)]
async fn an_accounts_two_work_at_once_and_a_limit_of_one_rests_that_one_alone() {
    let mut fixture = fixture().await;
    let codexes = Codexes::of(&mut fixture).await;
    let account = fixture.other;
    let (claude, codex) = (
        TeamMemberRef::Account(account),
        TeamMemberRef::Codex(account),
    );
    let (front, with_claude) = fixture.playing("Front").await;
    let (back, with_codex) = fixture.playing("Back").await;
    assert_eq!(with_claude.spec.worker, claude);
    assert_eq!(with_codex.spec.worker, codex);
    assert_eq!(fixture.view(&front).await.worker_name, "Lucky · Claude");
    assert_eq!(fixture.view(&back).await.worker_name, "Lucky · Codex");

    let until = later(60);
    with_codex.end(End::Limit {
        until: Some(until),
        detail: "You've hit your usage limit.".into(),
    });
    let view = fixture.until_that(&back, |view| view.wait.is_some()).await;
    let wait = view.wait.unwrap();
    assert_eq!(wait.reason, CrewWaitReason::Resting);
    assert_eq!(wait.until.map(|at| at.as_second()), Some(until.as_second()));
    let news = fixture.read_news().await;
    assert!(news.contains("Lucky · Codex"), "{news}");
    assert!(!news.contains("Lucky · Claude"), "{news}");
    assert_eq!(
        worker(&fixture, &codex).await.state,
        CrewWorkerState::Resting
    );
    assert_eq!(
        worker(&fixture, &claude).await.state,
        CrewWorkerState::Working
    );

    // Claude goes on, and its next task starts; the Codex's waits.
    let report = json!({"outcome": "succeeded", "summary": "x"});
    fixture.member(&front, "report", report).await.unwrap();
    with_claude.turn_ended("x").await;
    fixture.until(&front, CrewTaskState::Done).await;
    with_claude.end(End::Stopped);
    let next = fixture.start("Front").await;
    let run = fixture.engines.next().await;
    assert_eq!((&run.spec.task, &run.spec.worker), (&next, &claude));
    assert!(fixture.engines.is_idle().await);

    // It comes back by itself once its window started afresh.
    codexes.uses(account, 3);
    fixture.end_rest_by_time(&codex, true);
    fixture.crew.check_workers_now().await;
    fixture.crew.pass().await;
    let again = fixture.engines.next().await;
    assert_eq!((&again.spec.task, &again.spec.worker), (&back, &codex));
}

/// What the account's limit of work at once counts of the crew's.
#[tokio::test(start_paused = true)]
async fn an_accounts_tasks_at_work_are_counted_together_until_each_waits_or_is_done() {
    let mut fixture = fixture().await;
    let _codexes = Codexes::of(&mut fixture).await;
    let counted = |fixture: &Fixture| {
        [fixture.other, fixture.account].map(|account| fixture.crew.working_in(account))
    };
    assert_eq!(counted(&fixture), [0, 0]);
    let (front, with_claude) = fixture.playing("Front").await;
    let (back, with_codex) = fixture.playing("Back").await;
    let (_, _on_this_computer) = fixture.playing("Codex").await;
    assert_eq!(counted(&fixture), [2, 0]);

    with_codex.end(End::Limit {
        until: Some(later(60)),
        detail: "You've hit your usage limit.".into(),
    });
    fixture.until_that(&back, |view| view.wait.is_some()).await;
    assert_eq!(counted(&fixture), [1, 0], "it rests");
    let report = json!({"outcome": "succeeded", "summary": "x"});
    fixture.member(&front, "report", report).await.unwrap();
    with_claude.turn_ended("x").await;
    fixture.until(&front, CrewTaskState::Done).await;
    assert_eq!(
        counted(&fixture),
        [0, 0],
        "with its conversation still open"
    );
}

#[tokio::test(start_paused = true)]
async fn what_an_accounts_codex_reads_as_used_up_rests_it_before_any_task_finds_out() {
    let mut fixture = fixture().await;
    let codexes = Codexes::of(&mut fixture).await;
    let account = fixture.other;
    codexes.uses(account, 100);
    let task = fixture.start("Back").await;
    let view = fixture.until_that(&task, |view| view.wait.is_some()).await;
    assert_eq!(view.wait.unwrap().reason, CrewWaitReason::Resting);
    assert!(fixture.engines.is_idle().await);
    let read = worker(&fixture, &TeamMemberRef::Codex(account)).await;
    assert_eq!(read.state, CrewWorkerState::Resting);
    assert_eq!(read.windows[0].used_percent, Some(100));
    assert!(read.windows[0].is_limited);

    codexes.uses(account, 3);
    fixture.crew.kick();
    assert_eq!(fixture.engines.next().await.spec.task, task);
}

/// "Start now" is about the one it names: what was read of its windows counts no more.
#[tokio::test(start_paused = true)]
async fn the_person_ends_the_rest_of_one_of_an_accounts_two() {
    let mut fixture = fixture().await;
    let codexes = Codexes::of(&mut fixture).await;
    let account = fixture.other;
    let (claude, codex) = (
        TeamMemberRef::Account(account),
        TeamMemberRef::Codex(account),
    );
    codexes.uses(account, 100);
    let (_, with_claude) = fixture.playing("Front").await;
    with_claude.end(End::Limit {
        until: Some(later(60)),
        detail: "You've hit your session limit".into(),
    });
    let task = fixture.start("Back").await;
    fixture.until_that(&task, |view| view.wait.is_some()).await;
    assert!(fixture.engines.is_idle().await, "both rest");

    fixture.crew.end_rest(codex.clone().into()).await.unwrap();
    let run = fixture.engines.next().await;
    assert_eq!((&run.spec.task, &run.spec.worker), (&task, &codex));
    assert_eq!(
        worker(&fixture, &claude).await.state,
        CrewWorkerState::Resting
    );
    assert!(fixture.engines.is_idle().await, "its Claude rests on");
}

#[tokio::test(start_paused = true)]
async fn the_quota_is_asked_for_only_of_an_account_whose_codex_has_work() {
    let mut fixture = fixture().await;
    let codexes = Codexes::of(&mut fixture).await;
    let needed = || codexes.needed();
    fixture.crew.watch_quota().await;
    assert_eq!(needed(), HashSet::new(), "a card alone does nothing");
    let (_, claude) = fixture.playing("Front").await;
    fixture.crew.watch_quota().await;
    assert_eq!(needed(), HashSet::new(), "its Claude is at work");
    let (task, run) = fixture.playing("Back").await;
    fixture.crew.watch_quota().await;
    assert_eq!(needed(), HashSet::from([fixture.other]));
    run.end(End::Limit {
        until: Some(later(60)),
        detail: "You've hit your usage limit.".into(),
    });
    fixture.until_that(&task, |view| view.wait.is_some()).await;
    fixture.crew.watch_quota().await;
    assert_eq!(
        needed(),
        HashSet::from([fixture.other]),
        "so that it hears of the end"
    );
    drop(claude);
}

#[tokio::test(start_paused = true)]
async fn a_nearly_full_window_is_told_with_whose_it_is() {
    let mut fixture = fixture().await;
    let codexes = Codexes::of(&mut fixture).await;
    let account = fixture.other;
    let (_, _run) = fixture.playing("Back").await;
    let mut events = fixture.events.subscribe();
    codexes.uses(account, 92);
    fixture.crew.watch_quota().await;
    let notice = told(&mut events, NoticeCode::CrewQuotaNearlyFull).expect("the person is told");
    assert_eq!(notice.instance, Some(account));
    // The name is the account's own: whose window it is comes beside it.
    assert_eq!(param(&notice, "name"), Some("Lucky"));
    assert_eq!(param(&notice, "provider"), Some("codex"));
    assert_eq!(param(&notice, "window"), Some("five_hour"));
    let news = fixture.read_news().await;
    assert!(
        news.contains("Lucky · Codex (Back) has used 92% of its 5-hour limit"),
        "{news}"
    );

    // Claude's says the same of itself, as the account has both.
    let reading = TeamQuotaReading {
        window: TeamQuotaWindow::FiveHour,
        minutes: None,
        name: None,
        source: Some(TeamQuotaSource::ClaudeCode),
        used_percent: Some(96),
        resets_at: Some(later(60)),
        is_limited: false,
        is_stale: false,
        observed_at: Timestamp::now(),
        runs_out_at: None,
    };
    let claude = TeamMemberRef::Account(account);
    fixture.team.observe_readings(&claude, vec![reading]).await;
    fixture.crew.watch_quota().await;
    let notice = told(&mut events, NoticeCode::CrewQuotaNearlyFull).expect("told of that too");
    assert_eq!(param(&notice, "name"), Some("Lucky"));
    assert_eq!(param(&notice, "provider"), Some("claude"));
    assert_eq!(param(&notice, "percent"), Some("96"));
}

/// What is asked before a conversation with another agent hands it something.
#[tokio::test(start_paused = true)]
async fn what_an_agent_has_nearly_used_up_is_said_with_when_it_has_room_again() {
    let mut fixture = fixture().await;
    let codexes = Codexes::of(&mut fixture).await;
    let account = fixture.other;
    let codex = TeamMemberRef::Codex(account);
    let nearly_full = |worker: &TeamMemberRef| fixture.crew.nearly_full(worker, None);
    assert_eq!(nearly_full(&codex), [], "nobody read it yet");
    codexes.uses(account, 89);
    assert_eq!(nearly_full(&codex), []);
    codexes.uses(account, 90);
    let read = codexes.quota(account).expect("it was read");
    assert_eq!(nearly_full(&codex), [read.windows[0].resets_at]);
    // The Claude of the same account has limits of its own.
    assert_eq!(nearly_full(&TeamMemberRef::Account(account)), []);

    // What the workspace allows is of no window, and nobody says when that is over.
    let of_the_workspace = CodexQuota {
        windows: Vec::new(),
        is_reached: true,
        is_workspace_limit: true,
        ..read
    };
    codexes
        .quotas
        .lock()
        .unwrap()
        .insert(account, of_the_workspace);
    assert_eq!(nearly_full(&codex), [None]);
}

/// Of a goal's lead the same is said, whichever of an account's two it is.
#[tokio::test(start_paused = true)]
async fn a_lead_that_is_nearly_out_is_told_of_with_whose_agent_it_is() {
    let mut fixture = fixture().await;
    let (own, both) = (fixture.account, fixture.other);
    Codexes::of(&mut fixture).await;
    let mut events = fixture.events.subscribe();
    let usage = LeadUsage {
        window: TeamQuotaWindow::Weekly,
        percent: 91,
        resets_at: None,
    };
    for (worker, provider) in [
        (TeamMemberRef::Codex(both), Some("codex")),
        (TeamMemberRef::Account(both), Some("claude")),
        (TeamMemberRef::Account(own), None),
    ] {
        fixture.crew.lead_alone(&fixture.goal, &worker, usage);
        let notice = told(&mut events, NoticeCode::CrewLeadNearlyFull).expect("told");
        assert_eq!(param(&notice, "provider"), provider, "{worker:?}");
        assert_eq!(notice.instance, worker.account());
    }
}

#[tokio::test(start_paused = true)]
async fn an_accounts_codex_nobody_is_signed_in_to_works_again_once_somebody_is() {
    let mut fixture = fixture().await;
    let codexes = Codexes::of(&mut fixture).await;
    let account = fixture.other;
    let codex = TeamMemberRef::Codex(account);
    let (task, run) = fixture.playing("Back").await;
    codexes.sign(account, CodexSignIn::SignedOut);
    run.end(End::Unavailable {
        problem: CrewProblem::SignedOut,
        detail: "nobody is signed in to Codex in this account".into(),
    });
    fixture.until(&task, CrewTaskState::Waiting).await;
    assert_eq!(*codexes.doubted.lock().unwrap(), [account]);
    let down = worker(&fixture, &codex).await;
    assert_eq!(down.state, CrewWorkerState::Unavailable);
    assert_eq!(down.problem, Some(CrewProblem::SignedOut));
    let claude = worker(&fixture, &TeamMemberRef::Account(account)).await;
    assert_eq!(claude.problem, None, "its Claude is another sign-in");
    fixture.crew.check_workers_now().await;
    assert!(fixture.engines.is_idle().await);

    codexes.sign(account, signed_in());
    fixture.crew.check_workers_now().await;
    fixture.crew.pass().await;
    assert_eq!(fixture.engines.next().await.spec.task, task);
}

/// The account says how its sign-in stands: nobody waits for the next look at who can work.
#[tokio::test(start_paused = true)]
async fn an_accounts_codex_goes_on_as_soon_as_somebody_signed_in_again() {
    let mut fixture = fixture().await;
    let codexes = Codexes::of(&mut fixture).await;
    let account = fixture.other;
    fixture.crew.start_worker_checks(fixture.stop.clone());
    let (task, run) = fixture.playing("Back").await;
    run.end(End::Unavailable {
        problem: CrewProblem::SignedOut,
        detail: "nobody is signed in to Codex in this account".into(),
    });
    fixture.until(&task, CrewTaskState::Waiting).await;
    let began = Instant::now();
    codexes.sign(account, CodexSignIn::Ended { email: None });
    assert!(fixture.engines.is_idle().await);
    codexes.sign(account, signed_in());
    assert_eq!(fixture.engines.next().await.spec.task, task);
    let took = began.elapsed();
    assert!(took < Duration::from_secs(5), "{took:?}");
}

/// Nobody's words answer what Codex itself asks: that is on a card in its conversation, for it
/// has no terminal.
#[tokio::test(start_paused = true)]
async fn what_codex_asks_itself_is_the_persons_to_answer_on_its_card() {
    for kind in [
        CrewQuestionKind::Plan,
        CrewQuestionKind::Permission,
        CrewQuestionKind::Question,
    ] {
        let mut fixture = fixture().await;
        let _codexes = Codexes::of(&mut fixture).await;
        let (task, mut run) = fixture.playing("Back").await;
        run.say(Output::Needs {
            kind,
            text: "May it?".into(),
            options: Vec::new(),
        })
        .await;
        let view = fixture.until(&task, CrewTaskState::Asking).await;
        let refused = fixture
            .lead("answer", json!({"task": task, "answer": "yes"}))
            .await
            .unwrap();
        assert_eq!(refused["answered"], false, "{refused}");
        for said in ["why", "next"] {
            let said = refused[said].as_str().unwrap();
            assert!(said.contains("on the card in its conversation"), "{said}");
            assert!(!said.contains("terminal"), "{said}");
        }
        let params = AnswerCrewTask {
            task: task.clone(),
            question: view.question.unwrap().id,
            answer: "yes".into(),
        };
        let error = fixture.crew.answer(params, CrewSpeaker::You).await;
        assert_eq!(error.unwrap_err().param("reason"), Some("in_terminal"));
        assert!(run.is_quiet(), "{kind:?}: nothing reached it");
    }
}

/// The reminder leads to its conversation: there is no terminal to open.
#[tokio::test(start_paused = true)]
async fn the_person_is_reminded_of_what_waits_in_its_conversation() {
    let mut fixture = fixture().await;
    let _codexes = Codexes::of(&mut fixture).await;
    for (member, place) in [("Back", Some("conversation")), ("Front", None)] {
        let (task, run) = fixture.playing(member).await;
        run.say(Output::Needs {
            kind: CrewQuestionKind::Permission,
            text: "May it?".into(),
            options: Vec::new(),
        })
        .await;
        let asked = fixture.until(&task, CrewTaskState::Asking).await;
        let due = asked.question.unwrap().at + SignedDuration::from_mins(11);
        let mut events = fixture.events.subscribe();
        fixture.crew.remind_held(due).await;
        let notice = told(&mut events, NoticeCode::CrewTerminalWaits).expect("reminded");
        assert_eq!(param(&notice, "task"), Some(task.as_str()));
        assert_eq!(param(&notice, "kind"), Some("permission"));
        assert_eq!(param(&notice, "place"), place, "{member}");
    }
}

/// A command goes to a conversation that runs, not to its goal; what one agent takes for a
/// command are words to the other. A goal may begin with a Codex's.
#[tokio::test(start_paused = true)]
async fn a_goal_takes_no_command_of_whoever_leads_it() {
    let mut fixture = fixture().await;
    let _codexes = Codexes::of(&mut fixture).await;
    let project = fixture.project.clone();
    let made = fixture
        .crew
        .add_member(cm_proto::AddCrewMember {
            project: project.clone(),
            member: NewCrewMember {
                is_lead: true,
                ..card("Second", TeamMemberRef::Codex(fixture.other), 1)
            },
        })
        .await
        .unwrap();
    let mut cards = made.members.into_iter();
    let second = cards.find(|card| card.name == "Second").unwrap().id;
    let start = |lead: Option<String>| StartCrewGoal {
        project: project.clone(),
        text: "/review the last change".into(),
        images: Vec::new(),
        folder: None,
        lead,
        base: None,
    };
    let refused = fixture.crew.start_goal(start(None)).await.unwrap_err();
    assert_eq!(refused.param("reason"), Some("command"), "Boss's Claude");
    let goal = fixture.crew.start_goal(start(Some(second))).await.unwrap();
    let refused = async |goal: &str, text: &str| {
        let words = cm_proto::SendCrewGoal {
            goal: goal.into(),
            key: "k1".into(),
            text: text.into(),
            images: Vec::new(),
        };
        let refused = fixture.crew.send_goal(words).await.err();
        refused.map(|error| error.param("reason").unwrap_or_default().to_owned())
    };
    let command = Some("command".to_owned());
    assert_eq!(refused(&goal.id, "/init, as we say").await, None);
    assert_eq!(refused(&goal.id, "/review the last change").await, command);
    assert_eq!(refused(&fixture.goal, "/init, as we say").await, command);
}

#[tokio::test(start_paused = true)]
async fn a_new_project_is_led_by_the_one_asked_for_else_by_whom_the_account_talks_to() {
    let mut fixture = fixture().await;
    let codexes = Codexes::of(&mut fixture).await;
    let (both, crew) = (fixture.other, Arc::clone(&fixture.crew));
    let folder = fixture.repo.display().to_string();
    let led_by = async |account: InstanceId, provider: Option<Provider>| {
        let made = crew
            .create_project(NewCrewProject {
                name: None,
                folders: vec![folder.clone()],
                lead: Some(account),
                lead_provider: provider,
            })
            .await
            .unwrap();
        made.members[0].worker.clone()
    };
    let (claude, codex) = (TeamMemberRef::Account(both), TeamMemberRef::Codex(both));
    assert_eq!(led_by(both, None).await, claude, "as an older window asks");
    assert_eq!(led_by(both, Some(Provider::Claude)).await, claude);
    assert_eq!(led_by(both, Some(Provider::Codex)).await, codex);

    // An account with Codex alone.
    let own = fixture.account;
    codexes.sign(own, signed_in());
    fixture
        .store
        .call(move |store| {
            let mut account = store.instance(own)?.unwrap();
            (account.has_claude, account.has_codex) = (false, true);
            store.update_instance(&account)
        })
        .await
        .unwrap();
    assert_eq!(led_by(own, None).await, TeamMemberRef::Codex(own));
}

/// What a removal of the account's Codex asks before it takes anything.
#[tokio::test(start_paused = true)]
async fn an_accounts_codex_is_at_a_goal_only_while_it_does_something_for_it() {
    let mut fixture = fixture().await;
    let _codexes = Codexes::of(&mut fixture).await;
    let codex = TeamMemberRef::Codex(fixture.other);
    let goal = fixture.goal.clone();
    let title = fixture.crew.goal_view(&goal).unwrap().title;
    let at_hand = || fixture.crew.goal_at_hand(&codex);
    let update = async |update: LeadUpdate| {
        fixture.crew.update(&goal, update).await.unwrap();
    };
    update(LeadUpdate {
        state: Some(CrewGoalState::Starting),
        lead: Some(codex.clone()),
        ..LeadUpdate::default()
    })
    .await;
    assert_eq!(at_hand(), None, "it leads nothing");
    let leads = (codex.clone(), goal.clone());
    fixture.leads.led.lock().unwrap().push(leads);
    assert_eq!(at_hand().as_ref(), Some(&title), "its conversation starts");
    update(LeadUpdate {
        state: Some(CrewGoalState::Idle),
        ..LeadUpdate::default()
    })
    .await;
    assert_eq!(at_hand(), None, "it waits for the person");
    fixture.crew.turn_state(&goal, true, None);
    assert_eq!(at_hand().as_ref(), Some(&title));
    let claude = TeamMemberRef::Account(fixture.other);
    let is_its = fixture.crew.goal_at_hand(&claude).is_some();
    assert!(!is_its, "that is another one");
    fixture.crew.turn_state(&goal, false, None);
    assert_eq!(at_hand(), None);
    update(LeadUpdate {
        goes_on_at: Some(Some(later(1))),
        ..LeadUpdate::default()
    })
    .await;
    assert_eq!(
        at_hand(),
        Some(title),
        "a passing failure cut its turn short"
    );
}
