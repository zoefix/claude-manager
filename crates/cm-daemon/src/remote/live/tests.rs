//! The Live Activity's summaries on a paused clock, from a paired iPhone's conversations: when
//! they go, what each says to a phone that shows detail and one that does not, what its need
//! offers, and the server's refusals.

mod codex_allow;

use std::sync::Arc;
use std::time::Duration;

use cm_chat_proto::{
    ChatListEntry, ChatRef, ConversationState, InstanceId, PermissionModeId, Provider,
};
use cm_remote::api::{Account, CodexStanding, SeenDigest};
use cm_remote::live::{
    LIVE_ACT_ALLOW, LIVE_ACT_DENY, LiveItemKind, LiveItemState, LiveKey, LiveNeedKind, LivePhase,
    LiveStepKind, LiveSummary,
};
use cm_remote::{ComputerId, PushKeyRing, PushMessage, PushMessageKind};
use serde_json::json;

use super::send::{LiveRefusal, LiveSubmission};
use crate::remote::api::ChatChange;
use crate::remote::push::Desk;
use crate::remote::testing::chats::{chat, entry, live};
use crate::remote::testing::machine::work;
use crate::remote::tests::api::{Api, connected_at, permission};

const TURN_STARTED: i64 = 1_765_399_000;

/// The person at the computer looks at the conversation.
struct Watching;

impl Desk for Watching {
    fn is_watching(&self, _chat: &ChatRef) -> bool {
        true
    }
}

async fn phone(desk: Arc<dyn Desk>, is_detailed: bool, kinds: serde_json::Value) -> Api {
    let mut api = connected_at(
        Arc::new(crate::remote::accounts::NoAccounts::default()),
        Arc::new(crate::remote::crew::NoCrews::default()),
        desk,
    )
    .await;
    api.call(
        "push.setPrefs",
        json!({"language": "en", "isDetailed": is_detailed, "kinds": kinds}),
    )
    .await
    .unwrap();
    api
}

async fn detailed() -> Api {
    phone(
        Arc::new(crate::remote::push::Away),
        true,
        json!(["needsYou", "finished"]),
    )
    .await
}

impl Api {
    fn lives(&self) -> Vec<LiveSubmission> {
        self.harness.server.lives()
    }

    /// The summary for this phone in `submission`, opened as the phone opens it.
    fn summary(&self, submission: &LiveSubmission) -> LiveSummary {
        let key = LiveKey::derive(self.phone.push_key.as_ref().expect("paired"));
        let computer = ComputerId::parse(&submission.computer_id).unwrap();
        let phone = submission
            .phones
            .iter()
            .find(|phone| phone.device == self.phone.device.to_string())
            .expect("this phone's summary");
        key.open(computer, phone.state.as_deref().expect("a state"))
            .expect("the phone opens it")
    }

    fn last_summary(&self) -> LiveSummary {
        self.summary(self.lives().last().expect("a submission"))
    }

    /// The conversation replies, its last line `line`.
    fn replies(&self, line: &str) {
        let mut state = live(PermissionModeId::Default);
        state.status.state = ConversationState::Replying;
        state.status.turn_started_at = cm_chat_proto::Timestamp::from_second(TURN_STARTED).ok();
        state.last_line = Some(line.to_owned());
        self.chats.set(chat(), state);
        self.tell(ConversationState::Replying, false);
    }

    /// Claude Code says `line` in the reply: its list entry stays as it was.
    fn says(&self, line: &str) {
        let mut state = live(PermissionModeId::Default);
        state.status.state = ConversationState::Replying;
        state.status.turn_started_at = cm_chat_proto::Timestamp::from_second(TURN_STARTED).ok();
        state.last_line = Some(line.to_owned());
        self.chats.set(chat(), state);
    }

    fn tell(&self, state: ConversationState, is_unseen: bool) {
        self.chats
            .tell(ChatChange::Listed(Box::new(entry(state, is_unseen))));
    }

    /// The conversation comes to wait on the approval of `command`.
    fn asks_to_run(&self, command: &str) {
        let mut state = live(PermissionModeId::Default);
        state.status.state = ConversationState::NeedsApproval;
        state.cards = vec![permission("request-1", command)];
        self.chats.set(chat(), state);
        self.tell(ConversationState::NeedsApproval, false);
    }

    fn approval(&self) -> PushMessage {
        let key = self.phone.push_key.clone().expect("paired");
        self.harness
            .server
            .pushes()
            .iter()
            .map(|push| {
                PushKeyRing::new(key.clone())
                    .open_message(&push.payload)
                    .unwrap()
            })
            .find(|message| message.kind == PushMessageKind::Approval)
            .expect("the card's notification")
    }
}

#[tokio::test(start_paused = true)]
async fn work_goes_at_once_and_changes_fold_into_one_after_fifteen_seconds() {
    let mut api = detailed().await;
    api.replies("Reading the tests");
    api.idle(Duration::from_secs(2)).await;
    let lives = api.lives();
    assert_eq!(lives.len(), 1, "{lives:?}");
    assert!(lives[0].active && !lives[0].urgent);
    let summary = api.summary(&lives[0]);
    assert_eq!(summary.p, LivePhase::Run);
    assert_eq!(summary.n, "Studio");
    let item = &summary.i[0];
    assert_eq!((item.k, item.s), (LiveItemKind::Chat, LiveItemState::Work));
    assert_eq!(item.h.as_deref(), Some("Fix login"));
    assert_eq!(item.w.as_deref(), Some("Work"));
    assert_eq!(item.a, u64::try_from(TURN_STARTED).unwrap());
    let step = item.x.as_ref().unwrap();
    assert_eq!(step.k, LiveStepKind::Reply);
    assert_eq!(step.t.as_deref(), Some("Reading the tests"));
    assert!(item.r.as_ref().unwrap().starts_with("c/a1a1a1a1-"));

    for line in ["Running the tests", "Fixing a test", "Running them again"] {
        api.idle(Duration::from_secs(3)).await;
        api.replies(line);
    }
    api.idle(Duration::from_secs(2)).await;
    assert_eq!(api.lives().len(), 1, "nothing before fifteen seconds");
    api.idle(Duration::from_secs(5)).await;
    assert_eq!(api.lives().len(), 2, "the changes went as one");
    let summary = api.last_summary();
    assert_eq!(
        summary.i[0].x.as_ref().unwrap().t.as_deref(),
        Some("Running them again")
    );
    assert!(summary.t > 0, "the time is the computer's");
}

#[tokio::test(start_paused = true)]
async fn a_new_line_that_changes_no_list_entry_still_goes_after_fifteen_seconds() {
    let mut api = detailed().await;
    api.replies("Reading the tests");
    api.idle(Duration::from_secs(2)).await;
    assert_eq!(api.lives().len(), 1);
    api.says("Running the tests");
    api.idle(Duration::from_secs(10)).await;
    assert_eq!(api.lives().len(), 1, "nothing before fifteen seconds");
    api.idle(Duration::from_secs(6)).await;
    assert_eq!(api.lives().len(), 2, "the line was read again");
    let summary = api.last_summary();
    assert_eq!(
        summary.i[0].x.as_ref().unwrap().t.as_deref(),
        Some("Running the tests")
    );
    api.idle(Duration::from_secs(60)).await;
    assert_eq!(api.lives().len(), 2, "read again, unchanged, nothing sent");
}

#[tokio::test(start_paused = true)]
async fn an_urgent_need_goes_at_once_with_the_answer_its_notification_offered() {
    let mut api = detailed().await;
    api.replies("Reading the tests");
    api.idle(Duration::from_secs(3)).await;
    api.asks_to_run("pnpm test");
    api.idle(Duration::from_secs(4)).await;
    assert_eq!(api.lives().len(), 1, "not urgent before five seconds");
    api.idle(Duration::from_secs(3)).await;
    let lives = api.lives();
    assert_eq!(lives.len(), 2, "before the fifteen seconds were up");
    assert!(lives[1].active && lives[1].urgent);
    let summary = api.summary(&lives[1]);
    assert_eq!(summary.i[0].s, LiveItemState::You);
    let need = summary.y.as_ref().expect("a need");
    assert_eq!((need.i, need.k), (0, LiveNeedKind::Approval));
    assert_eq!(need.tl.as_deref(), Some("Bash"));
    assert_eq!(need.q.as_deref(), Some("pnpm test"));
    assert!(!need.qc);
    assert_eq!(need.act, LIVE_ACT_ALLOW | LIVE_ACT_DENY);
    let answer = need.ans.as_ref().unwrap();
    let pushed = api.approval();
    assert_eq!(answer.s, Some(SeenDigest::of(&pushed).to_hex()));
    assert_eq!(answer.k, "request-1");
    assert_eq!(answer.a, chat().instance.as_uuid().hyphenated().to_string());
    assert_eq!(answer.c, chat().session);
    assert!(pushed.collapse_id.ends_with(&format!(".{}", answer.ct)));
}

#[tokio::test(start_paused = true)]
async fn a_heartbeat_every_ten_minutes_while_anything_works() {
    let mut api = detailed().await;
    api.replies("Reading the tests");
    api.idle(Duration::from_secs(2)).await;
    assert_eq!(api.lives().len(), 1);
    api.idle(Duration::from_secs(9 * 60)).await;
    assert_eq!(api.lives().len(), 1);
    api.idle(Duration::from_secs(60)).await;
    assert_eq!(api.lives().len(), 2);
    api.idle(Duration::from_secs(10 * 60)).await;
    assert_eq!(api.lives().len(), 3);
}

#[tokio::test(start_paused = true)]
async fn done_goes_once_twenty_seconds_after_the_last_item_went() {
    let mut api = detailed().await;
    api.replies("Reading the tests");
    api.idle(Duration::from_secs(2)).await;
    api.tell(ConversationState::Idle, true);
    api.idle(Duration::from_secs(18)).await;
    assert_eq!(api.lives().len(), 1, "the grace says nothing new");
    api.idle(Duration::from_secs(4)).await;
    let lives = api.lives();
    assert_eq!(lives.len(), 2);
    assert!(!lives[1].active && !lives[1].urgent);
    let summary = api.summary(&lives[1]);
    assert_eq!(summary.p, LivePhase::Done);
    assert!(summary.i.is_empty());
    assert_eq!(summary.d, 1);
    assert_eq!(summary.f.as_deref(), Some("Fix login"));
    api.idle(Duration::from_secs(30 * 60)).await;
    assert_eq!(api.lives().len(), 2, "and then nothing");
}

/// What works in an account with Codex alone begins no activity on a phone that does not hear of
/// such an account; what works beside it does, without it.
#[tokio::test(start_paused = true)]
async fn an_account_with_codex_alone_works_only_for_a_phone_that_knows_it() {
    for (feature, hears) in [("crew2", false), ("codex", true)] {
        let mut api = detailed().await;
        let alone = Account {
            has_claude: false,
            codex: Some(CodexStanding::Ready),
            ..work()
        };
        api.machine.have(vec![alone]);
        api.call(
            "computer.get",
            json!({"chat": {"protocol": 1}, "features": [feature]}),
        )
        .await
        .unwrap();
        api.replies("Reading the tests");
        api.idle(Duration::from_secs(2)).await;
        let is_told = api
            .lives()
            .iter()
            .any(|submission| !submission.phones.is_empty());
        assert_eq!(is_told, hears, "{feature}");

        // Claude moves in, and what works is told to both.
        api.machine.have(vec![work()]);
        api.says("Running the tests");
        api.idle(Duration::from_secs(20)).await;
        let summary = api.last_summary();
        assert_eq!((summary.p, summary.i.len()), (LivePhase::Run, 1));
    }
}

/// Claude works, and beside it an account with Codex alone: on a phone that does not hear of that
/// account the activity ends with Claude's work, however long the other goes on.
#[tokio::test(start_paused = true)]
async fn an_older_phone_is_told_that_claude_is_done_while_codex_alone_goes_on() {
    for (feature, hears) in [("crew2", false), ("codex", true)] {
        let mut api = detailed().await;
        let alone = Account {
            id: InstanceId::from(uuid::Uuid::from_bytes([0xb2; 16])),
            has_claude: false,
            codex: Some(CodexStanding::Ready),
            ..work()
        };
        let mut beside = entry(ConversationState::Replying, false);
        beside.chat.instance = alone.id;
        beside.provider = Provider::Codex;
        api.machine.have(vec![work(), alone]);
        api.call(
            "computer.get",
            json!({"chat": {"protocol": 1}, "features": [feature]}),
        )
        .await
        .unwrap();
        let tell_beside = |api: &Api, state| {
            let entry = ChatListEntry {
                state,
                ..beside.clone()
            };
            api.chats.tell(ChatChange::Listed(Box::new(entry)));
        };
        let last = |api: &Api| {
            let last = api.lives().pop().expect("a submission");
            let summary = api.summary(&last);
            ((last.active, last.urgent), summary.p, summary.i.len())
        };
        api.replies("Reading the tests");
        tell_beside(&api, ConversationState::Replying);
        api.idle(Duration::from_secs(20)).await;
        let both = if hears { 2 } else { 1 };
        assert_eq!(last(&api), ((true, false), LivePhase::Run, both));

        // Codex waits for the person: that is urgent where the phone reads of it.
        tell_beside(&api, ConversationState::NeedsApproval);
        api.idle(Duration::from_secs(20)).await;
        assert_eq!(last(&api), ((true, hears), LivePhase::Run, both));

        api.tell(ConversationState::Idle, true);
        api.idle(Duration::from_secs(40)).await;
        let goes_on = ((true, true), LivePhase::Run, 1);
        let is_done = ((false, false), LivePhase::Done, 0);
        assert_eq!(last(&api), if hears { goes_on } else { is_done });
        let told = api.lives().len();
        api.idle(Duration::from_secs(25 * 60)).await;
        let heartbeats = if hears { 2 } else { 0 };
        assert_eq!(api.lives().len(), told + heartbeats, "{feature}");

        tell_beside(&api, ConversationState::Idle);
        api.idle(Duration::from_secs(40)).await;
        assert_eq!(last(&api), is_done);
        let ends = usize::from(hears);
        assert_eq!(api.lives().len(), told + heartbeats + ends, "said once");
    }
}

/// The lock screen names who asks; one that does not know Codex goes on as it did.
#[tokio::test(start_paused = true)]
async fn what_codex_asks_is_said_to_be_its_own_to_a_phone_that_knows_it() {
    // Its folder is news to an app that does not know that a command of Codex's names it.
    let both = LIVE_ACT_ALLOW | LIVE_ACT_DENY;
    for (feature, provider, act) in [
        ("crew2", Provider::Claude, LIVE_ACT_DENY),
        ("codex", Provider::Codex, both),
    ] {
        let mut api = detailed().await;
        api.call(
            "computer.get",
            json!({"chat": {"protocol": 1}, "features": [feature]}),
        )
        .await
        .unwrap();
        let mut state = live(PermissionModeId::Default);
        state.provider = cm_model::Provider::Codex;
        state.status.state = ConversationState::NeedsApproval;
        let asked = format!("pnpm test\n\ncwd: {}", state.folder);
        state.cards = vec![permission("request-1", &asked)];
        api.chats.set(chat(), state);
        let mut asks = entry(ConversationState::NeedsApproval, false);
        asks.provider = Provider::Codex;
        api.chats.tell(ChatChange::Listed(Box::new(asks)));
        api.idle(Duration::from_secs(8)).await;
        let need = api.last_summary().y.expect("a need");
        assert_eq!((need.k, need.pv), (LiveNeedKind::Approval, provider));
        assert_eq!(need.act, act, "{feature}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_removed_phone_is_told_to_drop_this_computers_summary() {
    let mut api = detailed().await;
    api.replies("Reading the tests");
    api.idle(Duration::from_secs(2)).await;
    assert_eq!(api.lives().len(), 1);
    api.harness
        .remote
        .remove_phone(api.id.to_string(), false)
        .await
        .unwrap();
    // Its last phone gone, the computer leaves the relay: nothing more reaches this one.
    tokio::time::sleep(Duration::from_secs(2)).await;
    let lives = api.lives();
    assert_eq!(lives.len(), 2);
    assert_eq!(lives[1].phones.len(), 1);
    assert_eq!(lives[1].phones[0].device, api.phone.device.to_string());
    assert_eq!(lives[1].phones[0].state, None);
    api.replies("Running the tests");
    tokio::time::sleep(Duration::from_secs(20 * 60)).await;
    assert!(
        api.lives()[2..]
            .iter()
            .all(|submission| submission.phones.is_empty()),
        "never again"
    );
}

#[tokio::test(start_paused = true)]
async fn without_detail_no_title_command_or_allow_goes() {
    let mut api = phone(
        Arc::new(crate::remote::push::Away),
        false,
        json!(["needsYou", "finished"]),
    )
    .await;
    api.replies("Reading the secret plan");
    api.idle(Duration::from_secs(3)).await;
    api.asks_to_run("pnpm test");
    api.idle(Duration::from_secs(7)).await;
    let summary = api.last_summary();
    let item = &summary.i[0];
    assert_eq!(item.s, LiveItemState::You);
    assert_eq!((item.h.as_ref(), item.w.as_ref()), (None, None));
    let need = summary.y.as_ref().unwrap();
    assert_eq!((need.q.as_ref(), need.tl.as_ref()), (None, None));
    assert_eq!(need.act, LIVE_ACT_DENY, "only 拒絕");
    assert_eq!(need.ans.as_ref().unwrap().s, None);
    for submission in api.lives() {
        let summary = api.summary(&submission);
        assert!(summary.f.is_none());
        for item in &summary.i {
            assert!(item.h.is_none() && item.w.is_none());
            assert!(
                item.x
                    .as_ref()
                    .is_none_or(|x| x.t.is_none() && x.m.is_none())
            );
        }
    }
}

#[tokio::test(start_paused = true)]
async fn a_need_without_its_notification_has_no_buttons() {
    let mut api = phone(
        Arc::new(crate::remote::push::Away),
        true,
        json!(["finished"]),
    )
    .await;
    api.asks_to_run("pnpm test");
    api.idle(Duration::from_secs(8)).await;
    assert!(api.harness.server.pushes().is_empty());
    let lives = api.lives();
    assert!(lives.last().unwrap().urgent);
    let need = api.last_summary().y.unwrap();
    assert_eq!(need.k, LiveNeedKind::Approval);
    assert_eq!(need.act, 0);
    assert_eq!((need.q, need.ans), (None, None));
}

#[tokio::test(start_paused = true)]
async fn a_command_over_two_hundred_bytes_offers_only_deny() {
    let mut api = detailed().await;
    let command = format!("echo {}", "x".repeat(300));
    api.asks_to_run(&command);
    api.idle(Duration::from_secs(8)).await;
    assert!(
        api.approval().actions.allow,
        "the notification says it whole"
    );
    let need = api.last_summary().y.unwrap();
    assert!(need.qc);
    assert_eq!(need.q.unwrap().len(), 200);
    assert_eq!(need.act, LIVE_ACT_DENY);
    assert_eq!(need.ans.unwrap().s, None);
}

#[tokio::test(start_paused = true)]
async fn a_conversation_watched_at_the_computer_counts_only_once_it_needs_the_person() {
    let mut api = phone(Arc::new(Watching), true, json!(["needsYou"])).await;
    api.replies("Reading the tests");
    api.idle(Duration::from_secs(30)).await;
    assert!(api.lives().is_empty());
    api.asks_to_run("pnpm test");
    api.idle(Duration::from_secs(8)).await;
    let lives = api.lives();
    assert!(!lives.is_empty());
    assert!(lives.last().unwrap().urgent);
}

#[tokio::test(start_paused = true)]
async fn after_a_server_without_the_path_nothing_goes_for_six_hours() {
    let mut api = detailed().await;
    api.harness
        .server
        .refuse_next_live(LiveRefusal::Unsupported);
    api.replies("Reading the tests");
    api.idle(Duration::from_secs(2)).await;
    assert_eq!(api.lives().len(), 1);
    for minute in 0..6 * 60 - 1 {
        api.replies(&format!("Step {minute}"));
        api.idle(Duration::from_secs(60)).await;
    }
    assert_eq!(api.lives().len(), 1);
    api.idle(Duration::from_secs(2 * 60)).await;
    assert_eq!(api.lives().len(), 2);
}
