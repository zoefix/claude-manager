//! A goal that an account's Codex leads: to the work branch, how it breaks off and goes on, and
//! who takes it over from whom.

use std::path::Path;
use std::time::Duration;

use cm_client::Client;
use cm_daemon::testing::{CodexTurn, GuestCodex, LeadConnection};
use cm_model::Provider;
use cm_proto::chat::{CardAnswer, PermissionModeId, PlanDecision};
use cm_proto::{
    ApiError, CrewGoal, CrewGoalState, CrewGoalWaitReason, HoldCrewMember, RemoveProvider,
    SendCrewGoal, TeamHandoverCause, TeamMemberRef, method,
};
use jiff::Timestamp;
use serde_json::json;

use crate::common::{codex as accounts, eventually};
use crate::crew_chat::{LIMIT, entered, failed_end, filled, hello, took, turn_end};
use crate::hidden::shown;
use crate::support::{Whole, answer, call, commit, report, start};

pub const GOAL: &str = "Fix the login page";
/// How the first words to a conversation that takes a goal over begin.
pub const TAKEN_OVER: &str = "[Pilot handed over from";

/// A goal with Boss's Codex, in the turn that the person's first words began.
pub struct Led {
    pub project: String,
    pub goal: String,
    pub guest: GuestCodex,
    pub turn: CodexTurn,
    pub thread: String,
    pub tools: LeadConnection,
}

impl Led {
    pub async fn by_codex(whole: &Whole, words: &str) -> Self {
        let project = whole.project_led_by(Some(Provider::Codex)).await.id;
        let goal = whole.begin(&project, words).await;
        let guest = whole.guest(whole.boss);
        let turn = guest.turn(words).await;
        let thread = turn.thread().to_owned();
        whole
            .until_goal(&project, &goal, "in its conversation", |goal| {
                goal.state == CrewGoalState::Running
                    && goal.session.as_deref() == Some(thread.as_str())
            })
            .await;
        let tools = whole.codex_tools(whole.boss, &thread, true).await;
        Self {
            project,
            goal,
            guest,
            turn,
            thread,
            tools,
        }
    }
}

/// The goal once `worker` leads it, which took it over in a conversation of its own.
pub async fn taken_over(
    whole: &Whole,
    project: &str,
    goal: &str,
    worker: TeamMemberRef,
) -> CrewGoal {
    let is_its = |goal: &CrewGoal| {
        let lead = goal.lead.as_ref();
        goal.chat.is_some() && lead.is_some_and(|lead| lead.worker == worker)
    };
    let moved = whole.until_goal(project, goal, "taken over", is_its).await;
    assert!(moved.lead_changes.last().unwrap().context_lost);
    moved
}

/// What the person says to `goal`, from its page.
pub fn words_to(goal: String, text: &str) -> SendCrewGoal {
    SendCrewGoal {
        goal,
        key: "k1".into(),
        text: text.into(),
        images: Vec::new(),
    }
}

pub fn has_begun_a_conversation(guest: &GuestCodex) -> bool {
    let asked = guest.take_asked();
    asked.iter().any(|(method, _)| method == "thread/start")
}

#[tokio::test(flavor = "multi_thread")]
async fn a_codex_leads_a_goal_to_the_work_branch() {
    let whole = Whole::start_with_codex().await;
    let Led {
        project,
        goal,
        guest,
        turn,
        thread,
        mut tools,
    } = Led::by_codex(&whole, GOAL).await;
    let claude = json!({ "account": whole.lucky });
    whole.add_member(&project, "後端", claude).await;
    let led = whole.goal_now(&project, &goal).await;
    let lead = led.lead.unwrap();
    assert_eq!(lead.worker, TeamMemberRef::Codex(whole.boss));
    assert_eq!(lead.name, "Boss · Codex");
    let opened = guest.opened(&thread);
    assert_eq!(opened["how"], "thread/start");
    let params = &opened["params"];
    assert_eq!(params["cwd"], json!(led.folder));
    assert_eq!(params["approvalPolicy"], "never");
    assert_eq!(params["sandbox"], "danger-full-access");
    let told = params.to_string();
    for account in [whole.boss, whole.lucky] {
        assert!(!told.contains(&account.to_string()), "{told}");
    }
    assert!(shown(&whole, &[&thread]).await.is_empty());

    // It hands the work out and ends its turn; the report begins its next one.
    let tasks =
        json!([{"title": "The server", "spec": "Write the server half.", "member": "後端"}]);
    let task = start(&mut tools, tasks).await.remove(0);
    turn.says("後端 writes it.");
    turn.ends();
    let member = whole.member(&task, "Write the server half.").await;
    member.lines(took("m1", &filled(&member).remove(0)));
    let at_work = whole
        .until(&task, "at work", |task| task.session.is_some())
        .await;
    let worktree = at_work.worktree.unwrap();
    commit(Path::new(&worktree), "app.txt", "hello, server\n");
    let mut member_tools = whole.member_tools(whole.lucky, &member).await;
    report(&mut member_tools, "The server answers").await;
    member.line(turn_end("m1"));
    let turn = guest.turn("The server answers").await;
    assert_eq!(turn.thread(), thread);
    let merged = call(&mut tools, "merge", json!({ "tasks": [task] })).await;
    assert_eq!(merged["results"][0]["result"], "merged", "{merged}");
    let landed = call(&mut tools, "land", json!({})).await;
    assert_eq!(landed["landing"]["state"], "landed", "{landed}");
    let text = std::fs::read_to_string(whole.repo.join("app.txt")).unwrap();
    assert_eq!(text, "hello, server\n");
    turn.says("It is done.");
    turn.ends();

    // The person goes on with it there.
    let said = words_to(goal, "Thanks, what is left?");
    whole.cli.call::<method::CrewSendGoal>(said).await.unwrap();
    let turn = guest.turn("what is left?").await;
    assert_eq!(turn.thread(), thread);
    whole.stop().await;
}

/// A conversation with Codex takes these words for a command of its own. A goal that begins with
/// them is still a goal, and its lead reads them.
#[tokio::test(flavor = "multi_thread")]
async fn a_goal_that_reads_like_a_command_is_heard_by_its_codex() {
    let whole = Whole::start_with_codex().await;
    let words = "/review the last change";
    let led = Led::by_codex(&whole, words).await;
    let given = led.guest.given(&led.thread);
    assert_eq!(given, [format!("[Claude Manager] {words}")]);
    led.turn.ends();

    // Said later they are the command, which its conversation takes and the goal does not.
    let said = words_to(led.goal, words);
    let refused = whole.cli.call::<method::CrewSendGoal>(said).await;
    assert_eq!(refused.unwrap_err().param("reason"), Some("command"));
    whole.stop().await;
}

/// Neither agent can go on with the other's conversation, not even in one account.
#[tokio::test(flavor = "multi_thread")]
async fn the_accounts_claude_takes_the_goal_over_once_its_codex_is_used_up() {
    let whole = Whole::start_with_codex().await;
    let Led {
        project,
        goal,
        turn,
        thread,
        mut tools,
        ..
    } = Led::by_codex(&whole, GOAL).await;
    let claude = json!({ "account": whole.boss });
    whole.add_card(&project, "駕駛員 2", claude, true).await;
    let codex = json!({ "codex": whole.lucky });
    whole.add_member(&project, "前端", codex).await;
    let tasks = json!([{"title": "The page", "spec": "Write the page half.", "member": "前端"}]);
    let task = start(&mut tools, tasks).await.remove(0);
    let page = whole.guest(whole.lucky).turn("Write the page half.").await;

    let resets_at = Timestamp::from_second(Timestamp::now().as_second() + 3 * 3600).unwrap();
    turn.uses_up(resets_at);
    let claude = TeamMemberRef::Account(whole.boss);
    let moved = taken_over(&whole, &project, &goal, claude).await;
    let change = moved.lead_changes.last().unwrap();
    assert_eq!(change.from.as_ref().unwrap().name, "Boss · Codex");
    assert_eq!(change.to.name, "Boss · Claude");
    assert_eq!(change.cause, Some(TeamHandoverCause::FiveHourLimit));
    let mut lead = whole.lead(&project, &goal, TAKEN_OVER).await;
    assert_eq!(lead.chat.started_with()["isResumed"], false);
    for words in [
        "its conversation could not come along",
        "Goal: Fix the login page",
        "The page",
    ] {
        assert!(lead.first.contains(words), "{}", lead.first);
    }
    let late = tools.call("members", json!({})).await.and_then(answer);
    assert!(late.is_err(), "the goal is another's: {late:?}");
    let session = lead.goal.session.clone().unwrap();
    assert!(shown(&whole, &[&thread, &session]).await.is_empty());

    // What was under way ends with the new lead.
    let worktree = whole.task(&task).await.worktree.unwrap();
    commit(Path::new(&worktree), "app.txt", "hello, page\n");
    let mut member = whole.codex_tools(whole.lucky, page.thread(), false).await;
    report(&mut member, "The page is blue").await;
    page.ends();
    lead.hears_after("lead", "t2", "The page is blue").await;
    let merged = lead.call("merge", json!({ "tasks": [task] })).await;
    assert_eq!(merged["results"][0]["result"], "merged", "{merged}");
    whole.stop().await;
}

/// The other Codex comes first in the lineup, and is not what a goal goes to by itself.
#[tokio::test(flavor = "multi_thread")]
async fn a_codex_nearly_used_up_leaves_a_claude_its_note() {
    let whole = Whole::start_with_codex().await;
    let Led {
        project,
        goal,
        guest,
        turn,
        thread,
        ..
    } = Led::by_codex(&whole, GOAL).await;
    for (name, worker) in [
        ("駕駛員 2", json!({ "codex": whole.lucky })),
        ("駕駛員 3", json!({ "account": whole.lucky })),
    ] {
        whole.add_card(&project, name, worker, true).await;
    }
    guest.set_used(93);
    let window = accounts::window(&whole.daemon).await;
    let target = accounts::target(whole.boss);
    window.call::<method::CodexRefresh>(target).await.unwrap();
    turn.ends();
    let asked = "93% of its 5-hour usage, so the pilot card 駕駛員 3 takes this goal over";
    let turn = guest.turn(asked).await;
    assert_eq!(turn.thread(), thread);
    turn.says("The form is half done; its tests are next.");
    turn.ends();

    let claude = TeamMemberRef::Account(whole.lucky);
    let moved = taken_over(&whole, &project, &goal, claude).await;
    let change = moved.lead_changes.last().unwrap();
    assert_eq!(change.cause, Some(TeamHandoverCause::NearlyFull));
    let chat = whole.conversation(moved.chat.as_ref().unwrap()).await;
    chat.lines(hello());
    // Nothing was left to do: it is told with what the person says next.
    let said = words_to(goal, "How far is it?");
    whole.cli.call::<method::CrewSendGoal>(said).await.unwrap();
    let brief = entered(&chat, TAKEN_OVER).await;
    assert!(brief.contains("its tests are next."), "{brief}");
    assert!(!has_begun_a_conversation(&whole.guest(whole.lucky)));
    whole.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_goal_goes_to_a_codex_only_where_the_person_puts_it() {
    let whole = Whole::start_with_codex().await;
    let project = whole.project().await;
    let codex = json!({ "codex": whole.lucky });
    whole.add_card(&project.id, "駕駛員 2", codex, true).await;
    let lead = whole.goal(&project.id, GOAL).await;
    let (goal, guest) = (lead.goal.id.as_str(), whole.guest(whole.lucky));
    lead.chat.line(failed_end("lead", LIMIT));
    let waits = whole
        .until_goal(&project.id, goal, "waiting for a lead", |goal| {
            goal.state == CrewGoalState::Waiting && goal.waiting.is_some()
        })
        .await;
    let waiting = waits.waiting.unwrap();
    assert_eq!(waiting.reason, CrewGoalWaitReason::Resting);
    assert_eq!(waiting.worker.unwrap().name, "Boss · Claude");
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert!(!has_begun_a_conversation(&guest), "nobody asked it");

    let card = project.members.iter().find(|card| card.is_lead).unwrap();
    let held = HoldCrewMember {
        project: project.id.clone(),
        member: card.id.clone(),
        is_held: true,
    };
    whole
        .cli
        .call::<method::CrewHoldMember>(held)
        .await
        .unwrap();
    let turn = guest.turn(TAKEN_OVER).await;
    let brief = guest.given(turn.thread()).remove(0);
    assert!(brief.contains("Goal: Fix the login page"), "{brief}");
    let codex = TeamMemberRef::Codex(whole.lucky);
    let moved = taken_over(&whole, &project.id, goal, codex).await;
    assert_eq!(moved.lead_changes.last().unwrap().to.name, "Lucky · Codex");
    whole.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_turn_that_its_codex_took_along_is_gone_on_with() {
    let whole = Whole::start_with_codex().await;
    let led = Led::by_codex(&whole, GOAL).await;
    led.guest.crash();
    let words = "last turn was cut short by an error that passes";
    let turn = led.guest.turn(words).await;
    assert_eq!(turn.thread(), led.thread);
    assert_eq!(led.guest.opened(&led.thread)["how"], "thread/resume");
    let now = whole.goal_now(&led.project, &led.goal).await;
    assert_eq!(now.lead.unwrap().worker, TeamMemberRef::Codex(whole.boss));
    assert_eq!(now.session.as_deref(), Some(led.thread.as_str()));
    whole.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_codexs_plan_for_the_goal_waits_for_the_person() {
    let whole = Whole::start_with_codex().await;
    let led = Led::by_codex(&whole, GOAL).await;
    led.turn.plans("1. Paint the page blue.");
    led.turn.ends();
    let chat = whole.goal_now(&led.project, &led.goal).await.chat.unwrap();
    let then = PermissionModeId::AcceptEdits;
    let decision = PlanDecision::Approve { then };
    whole.decides(&chat, CardAnswer::Plan { decision }).await;
    let turn = led.guest.turn("Implement the plan.").await;
    assert_eq!(turn.thread(), led.thread);
    whole.stop().await;
}

/// Boss's account, to take one of its two out of.
struct Account<'a> {
    whole: &'a Whole,
    window: Client,
}

impl<'a> Account<'a> {
    async fn of(whole: &'a Whole) -> Self {
        let window = accounts::window(&whole.daemon).await;
        Self { whole, window }
    }

    async fn remove(&self, provider: Provider) -> Result<(), ApiError> {
        let asked = RemoveProvider {
            instance: self.whole.boss.to_string(),
            provider,
            deletes_records: false,
        };
        let removed = self.window.call::<method::InstanceRemoveProvider>(asked);
        removed.await.map(drop)
    }

    /// `provider` is at the goal, which nobody takes out meanwhile.
    async fn keeps(&self, provider: Provider) {
        let refused = self.remove(provider).await.unwrap_err();
        assert_eq!(refused.param("reason"), Some("crew_lead"));
        assert_eq!(refused.param("goalTitle"), Some(GOAL));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_codex_at_a_goal_stays_in_its_account() {
    let whole = Whole::start_with_codex().await;
    let led = Led::by_codex(&whole, GOAL).await;
    let account = Account::of(&whole).await;
    account.keeps(Provider::Codex).await;
    assert!(led.turn.is_running());

    led.turn.ends();
    eventually(|| async { account.remove(Provider::Codex).await.is_ok() }).await;
    let is_left = |goal: &CrewGoal| goal.chat.is_none();
    whole
        .until_goal(&led.project, &led.goal, "left by it", is_left)
        .await;
    whole.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_claude_at_a_goal_stays_in_its_account() {
    let whole = Whole::start_with_codex().await;
    let account = Account::of(&whole).await;
    let project = whole.project_led_by(Some(Provider::Claude)).await.id;
    let goal = whole.begin(&project, GOAL).await;
    let is_led = |goal: &CrewGoal| goal.chat.is_some();
    let led = whole.until_goal(&project, &goal, "led", is_led).await;
    assert_eq!(
        led.state,
        CrewGoalState::Starting,
        "its Claude Code said nothing yet"
    );
    account.keeps(Provider::Claude).await;
    let lead = whole.lead(&project, &goal, GOAL).await;
    account.keeps(Provider::Claude).await;

    lead.chat.line(turn_end("lead"));
    eventually(|| async { account.remove(Provider::Claude).await.is_ok() }).await;
    let is_left = |goal: &CrewGoal| goal.chat.is_none();
    whole
        .until_goal(&project, &goal, "left by it", is_left)
        .await;
    whole.stop().await;
}
