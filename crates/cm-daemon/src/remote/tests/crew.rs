//! 協作's methods over a real session: what each phone's switches refuse, method by method,
//! before the crew is reached, and how its conversations are gated. Here the crew could not be
//! read, so that whatever passes the switches is answered with that.

use std::time::Duration;

use cm_chat_proto::PermissionModeId;
use cm_proto::{RemoteAction, RemoteOutcome, UpdatePairedPhone};
use cm_remote::api::{ApiError, BusyReason, CrewRefusal, Method, PhoneCapability};
use serde_json::{Value, json};

use super::api::{Api, chat_json, command, connected};
use crate::remote::testing::chats::{account, chat, live};

const PROJECT: &str = "g1a2b3";
const GOAL: &str = "o1a2b3";
const TASK: &str = "t1a2b3";
const MEMBER: &str = "m1a2b3";
const LINEUP: &str = "l1a2b3";
const FOLDER: &str = "p0123456789abcdef01234567";

/// A sound request of each method of 協作.
fn body(method: Method) -> Option<Value> {
    let account = account();
    let card = json!({
        "name": "後端", "worker": { "account": account }, "isLead": false, "seats": 2,
    });
    Some(match method {
        Method::CrewOverview
        | Method::WatchCrew
        | Method::UnwatchCrew
        | Method::CrewHostUsage
        | Method::CrewFolders
        | Method::PauseCrew
        | Method::ResumeCrew => json!({}),
        Method::CrewGoals | Method::CrewHandbook | Method::CrewLineups => {
            json!({ "project": PROJECT })
        }
        Method::CrewGoal | Method::StopCrewGoal | Method::OpenCrewGoal | Method::LandCrewGoal => {
            json!({ "goal": GOAL })
        }
        Method::CrewTasks => json!({ "goal": GOAL }),
        Method::CrewTaskDetail
        | Method::CrewTranscript
        | Method::FollowCrewTask
        | Method::UnfollowCrewTask
        | Method::StopCrewTask => json!({ "task": TASK }),
        Method::CrewTaskText => json!({ "task": TASK, "of": "spec" }),
        Method::CrewMemberImage => json!({ "project": PROJECT, "member": MEMBER }),
        Method::CrewChoices | Method::EndCrewRest => json!({ "worker": { "account": account } }),
        Method::HoldCrewMember => {
            json!({ "project": PROJECT, "member": MEMBER, "isHeld": true })
        }
        Method::StartCrewGoal => json!({ "key": "k1", "project": PROJECT, "text": "Go" }),
        Method::SendCrewGoal => json!({ "goal": GOAL, "key": "k2", "text": "Go" }),
        Method::UpdateCrewGoal => json!({ "goal": GOAL, "title": "Login" }),
        Method::SendCrewTask => {
            json!({ "key": "k3", "task": TASK, "text": "Go", "interrupt": false })
        }
        Method::AnswerCrewTask => json!({ "task": TASK, "question": "q1", "answer": "A" }),
        Method::MoveCrewTask => json!({ "task": TASK, "member": MEMBER }),
        Method::MergeCrewTasks => json!({ "tasks": [TASK] }),
        Method::CloseCrewTask => json!({ "task": TASK, "how": "accepted" }),
        Method::CreateCrewProject => json!({ "key": "k4", "name": "Web", "folders": [FOLDER] }),
        Method::UpdateCrewProject => json!({ "project": PROJECT, "name": "Web" }),
        Method::DeleteCrewProject => json!({ "project": PROJECT }),
        Method::AddCrewMember => json!({ "key": "k5", "project": PROJECT, "member": card }),
        Method::UpdateCrewMember => json!({ "project": PROJECT, "id": MEMBER, "member": card }),
        Method::RemoveCrewMember => json!({ "project": PROJECT, "member": MEMBER }),
        Method::MoveCrewMember => json!({ "project": PROJECT, "member": MEMBER }),
        Method::SetCrewMemberImage => json!({ "project": PROJECT, "member": MEMBER }),
        Method::SetCrewHandbook => json!({ "project": PROJECT, "text": "Run the tests." }),
        Method::GiveCrewFolder => {
            json!({ "project": PROJECT, "folder": FOLDER, "account": account })
        }
        Method::ApplyCrewLineup | Method::DismissCrewLineup => json!({ "lineup": LINEUP }),
        Method::BeginCrewImage => json!({
            "for": { "kind": "goal", "goal": GOAL }, "mediaType": "image/png", "bytes": 8,
        }),
        Method::FinishCrewImage => json!({ "upload": "u1" }),
        Method::CrewInbox
        | Method::CrewWatches
        | Method::CrewJobs
        | Method::CrewMachines
        | Method::CrewWorktrees
        | Method::CrewAgents
        | Method::CrewOldWorktrees => json!({ "project": PROJECT }),
        Method::CrewDigest => json!({ "project": PROJECT, "day": "today" }),
        Method::AnswerCrewAsk => json!({ "goal": GOAL, "ask": "k1a2b3", "answer": "SQLite" }),
        Method::DismissCrewAsk => json!({ "goal": GOAL, "ask": "k1a2b3" }),
        Method::OpenCrewGoalAnew => json!({ "goal": GOAL }),
        Method::CrewReviewComments | Method::SendBackCrewReview | Method::CrewTaskDiff => {
            json!({ "task": TASK })
        }
        Method::ForkCrewTask => json!({ "key": "k6", "task": TASK, "direction": "Try B" }),
        // Stopping needs no more than the method does; any other action needs every switch.
        Method::CrewBatch => json!({ "key": "k7", "tasks": [TASK], "action": "stop" }),
        Method::HandInCrewTask => json!({ "task": TASK, "step": "withdraw" }),
        Method::CancelCrewWatch => json!({ "watch": "w1a2b3" }),
        Method::StopCrewJob => json!({ "project": PROJECT, "job": "j1" }),
        Method::ApproveCrewCommand => {
            json!({ "task": TASK, "question": "q1", "approve": true })
        }
        Method::RemoveCrewWorktree => json!({ "project": PROJECT, "id": "w1", "confirm": true }),
        Method::CleanCrewOldWorktrees => json!({ "project": PROJECT, "confirm": true }),
        Method::SetCrewAgentChoice => {
            json!({ "project": PROJECT, "agent": "a0001", "model": "gpt-5.5" })
        }
        Method::CrewHandover | Method::CrewFlow => json!({ "goal": GOAL }),
        Method::CrewDecisions => json!({ "project": PROJECT, "text": "database" }),
        Method::CrewDashboard => json!({ "project": PROJECT }),
        Method::CrewBoard => json!({ "goal": GOAL }),
        Method::CrewThread | Method::WakeCrewThread => json!({ "thread": "h0123456789ab" }),
        Method::PostCrewBoard => {
            json!({
                "key": "k8", "goal": GOAL, "kind": "question", "isToLead": true,
                "text": "Who owns auth?",
            })
        }
        Method::SettleCrewThread => json!({ "thread": "h0123456789ab", "to": "closed" }),
        _ => return None,
    })
}

/// Each method of 協作 this computer serves: one it does not serve yet answers `notYet` (see
/// `api.rs`), and the part that serves it gives it a request here.
fn methods() -> Vec<(Method, Value)> {
    Method::ALL
        .iter()
        .filter(|method| method.name().starts_with("crew."))
        .filter(|method| crate::remote::api::served::serves(**method))
        .map(|method| {
            let body = body(*method).unwrap_or_else(|| panic!("{method:?} has no request here"));
            (*method, body)
        })
        .collect()
}

async fn switches(api: &mut Api, can_send: bool, can_answer: bool, can_use_full_access: bool) {
    api.harness
        .remote
        .set_phone(UpdatePairedPhone {
            phone: api.id.to_string(),
            name: None,
            can_send: Some(can_send),
            can_answer: Some(can_answer),
            can_use_full_access: Some(can_use_full_access),
            can_start_stop: None,
            can_use_terminal: None,
        })
        .await
        .expect("set");
    let (_, body) = api.next_event().await;
    assert_eq!(body["kind"], "capabilitiesChanged");
}

/// Calls each method of 協作: a phone with `granted` is refused exactly those that need more, for
/// the first it lacks, and reaches the crew with the others.
async fn each_method_asks_for_its_switches(api: &mut Api, granted: &[PhoneCapability]) {
    // As the fourth phone version asks: what only `crew3` and `crew4` read is read too.
    let asked = json!({ "chat": { "protocol": 1 }, "features": ["crew2", "crew3", "crew4"] });
    api.call("computer.get", asked).await.expect("described");
    for (method, body) in methods() {
        // A phone may ask 120 times a minute.
        api.idle(Duration::from_secs(2)).await;
        let lacking = method
            .capabilities()
            .iter()
            .find(|needed| !granted.contains(needed));
        match (api.call(method.name(), body).await, lacking) {
            (Err(ApiError::NotAllowed { capability }), Some(_)) => {
                assert!(!granted.contains(&capability), "{method:?}: {capability:?}");
                assert!(method.capabilities().contains(&capability), "{method:?}");
            }
            (answer, Some(_)) => panic!("{method:?} was not refused: {answer:?}"),
            (Err(ApiError::NotAllowed { capability }), None) => {
                panic!("{method:?} asks for {capability:?}")
            }
            (Err(ApiError::Unsupported { what }), None) => {
                panic!("{method:?} did not reach the crew: {what}")
            }
            (_, None) => {}
        }
    }
}

#[tokio::test(start_paused = true)]
async fn a_phone_that_may_only_look_directs_nothing() {
    let mut api = connected().await;
    switches(&mut api, false, false, false).await;
    each_method_asks_for_its_switches(&mut api, &[PhoneCapability::View]).await;
    // Having the dashboard's command run sooner is sending as well.
    let refresh = json!({ "project": PROJECT, "refresh": true });
    assert_eq!(
        api.call("crew.dashboard", refresh).await,
        Err(ApiError::NotAllowed {
            capability: PhoneCapability::Send
        })
    );
}

#[tokio::test(start_paused = true)]
async fn a_phone_that_may_send_and_answer_stops_and_holds_and_no_more() {
    let mut api = connected().await;
    let granted = [
        PhoneCapability::View,
        PhoneCapability::Send,
        PhoneCapability::Answer,
    ];
    each_method_asks_for_its_switches(&mut api, &granted).await;
}

#[tokio::test(start_paused = true)]
async fn a_phone_with_every_switch_reaches_the_crew_with_every_method() {
    let mut api = connected().await;
    switches(&mut api, true, true, true).await;
    let granted = [
        PhoneCapability::View,
        PhoneCapability::Send,
        PhoneCapability::Answer,
        PhoneCapability::FullAccess,
    ];
    each_method_asks_for_its_switches(&mut api, &granted).await;
}

#[tokio::test(start_paused = true)]
async fn a_crew_that_could_not_be_read_says_so_and_what_failed_is_recorded() {
    let mut api = connected().await;
    switches(&mut api, true, true, true).await;
    let unreadable = ApiError::Crew {
        reason: CrewRefusal::CrewUnreadable,
        field: None,
        line: None,
    };
    for (method, body) in [
        ("crew.overview", json!({})),
        ("crew.followTask", json!({ "task": TASK })),
        (
            "crew.startGoal",
            json!({ "key": "k", "project": PROJECT, "text": "Go" }),
        ),
    ] {
        assert_eq!(api.call(method, body).await, Err(unreadable.clone()));
    }
    // Followed all the same: it says so once the crew can be read.
    let watched = api.call("crew.watch", json!({})).await.unwrap();
    assert!(watched["subscription"].is_u64(), "{watched}");
    let activity = api.activity().await;
    let started = activity
        .iter()
        .find(|entry| entry.action == RemoteAction::CrewStartGoal)
        .expect("recorded");
    assert_eq!(started.outcome, RemoteOutcome::Failed);
    assert_eq!(started.conversation.as_deref(), Some(PROJECT));
}

#[tokio::test(start_paused = true)]
async fn a_crews_conversation_is_commanded_as_one_in_full_access() {
    let mut api = connected().await;
    api.chats.set(chat(), live(PermissionModeId::Default));
    api.chats.give_to_crew(chat());
    let send = || json!({ "kind": "send", "text": "Go" });
    assert_eq!(
        api.call("chat.command", command("k1", send())).await,
        Err(ApiError::NotAllowed {
            capability: PhoneCapability::FullAccess
        }),
        "whatever mode it says it is in"
    );
    assert!(api.chats.commands().is_empty());
    // Stopping a turn never needs more than it does anywhere.
    api.call("chat.command", command("k2", json!({ "kind": "stop" })))
        .await
        .unwrap();
    api.switches(true, true).await;
    api.call("chat.command", command("k3", send()))
        .await
        .unwrap();
    assert_eq!(api.chats.commands().len(), 2);
}

#[tokio::test(start_paused = true)]
async fn a_crews_conversation_goes_on_through_the_crew_alone() {
    let mut api = connected().await;
    switches(&mut api, true, true, true).await;
    api.chats.give_to_crew(chat());
    let resume = json!({
        "chat": chat_json(), "key": "k1", "text": "Go", "confirmDangerous": true,
    });
    assert_eq!(
        api.call("chat.resume", resume).await,
        Err(ApiError::Unsupported {
            what: "crew".to_owned()
        })
    );
    assert!(api.chats.commands().is_empty() && api.chats.starts().is_empty());
}

#[tokio::test(start_paused = true)]
async fn while_the_daemon_starts_no_conversation_is_taken_for_another_than_a_crews() {
    let mut api = connected().await;
    switches(&mut api, true, true, true).await;
    api.chats.set(chat(), live(PermissionModeId::Default));
    api.chats.crews_unknown(true);
    let busy = Err(ApiError::Busy {
        reason: BusyReason::Unknown,
    });
    let resume = json!({
        "chat": chat_json(), "key": "k1", "text": "Go", "confirmDangerous": true,
    });
    assert_eq!(api.call("chat.resume", resume).await, busy);
    let send = json!({ "kind": "send", "text": "Go" });
    let sent = api.call("chat.command", command("k2", send.clone())).await;
    assert_eq!(sent, busy);
    assert!(api.chats.commands().is_empty());
    api.call("chat.command", command("k3", json!({ "kind": "stop" })))
        .await
        .unwrap();
    api.chats.crews_unknown(false);
    api.call("chat.command", command("k2", send)).await.unwrap();
    assert_eq!(api.chats.commands().len(), 2);
}

#[cfg(unix)]
mod asked {
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use async_trait::async_trait;
    use cm_proto::{GiveCrewFolder, HostUsage, TeamMemberRef};
    use cm_remote::api::CrewChoices;
    use cm_remote::{Message, Received};
    use pretty_assertions::assert_eq;
    use tokio::sync::{Semaphore, broadcast};

    use super::super::api::connected_to;
    use super::*;
    use crate::crew::Crew;
    use crate::crew::tests::fixture;
    use crate::remote::accounts::NoAccounts;
    use crate::remote::crew::{Crews, SharedFolder};

    /// An agent that takes its time to say what it offers.
    struct Slow {
        crew: Arc<Crew>,
        asked: AtomicUsize,
        answers: Semaphore,
    }

    #[async_trait]
    impl Crews for Slow {
        fn crew(&self) -> Result<Arc<Crew>, cm_proto::ApiError> {
            Ok(Arc::clone(&self.crew))
        }

        fn home(&self) -> PathBuf {
            PathBuf::from("/Users/nobody")
        }

        async fn shared_folders(&self) -> Result<Vec<SharedFolder>, cm_proto::ApiError> {
            Ok(Vec::new())
        }

        async fn give_folder(&self, _give: GiveCrewFolder) -> Result<(), cm_proto::ApiError> {
            Ok(())
        }

        async fn host_usage(&self) -> Result<HostUsage, cm_proto::ApiError> {
            Err(cm_proto::ApiError::internal("no computer"))
        }

        async fn choices(
            &self,
            _worker: &TeamMemberRef,
        ) -> Result<CrewChoices, cm_proto::ApiError> {
            self.asked.fetch_add(1, Ordering::SeqCst);
            let answered = self.answers.acquire().await;
            answered.expect("open").forget();
            Ok(CrewChoices::default())
        }

        fn events(&self) -> broadcast::Receiver<cm_proto::Event> {
            broadcast::channel(1).1
        }

        fn answered(&self) -> broadcast::Receiver<String> {
            broadcast::channel(1).1
        }
    }

    #[tokio::test(start_paused = true)]
    async fn few_programs_run_at_once_and_a_switch_turned_off_meanwhile_keeps_what_they_say() {
        let fixture = fixture().await;
        let slow = Arc::new(Slow {
            crew: Arc::clone(&fixture.crew),
            asked: AtomicUsize::new(0),
            answers: Semaphore::new(0),
        });
        let crews = Arc::clone(&slow) as Arc<dyn Crews>;
        let mut api = connected_to(Arc::new(NoAccounts::default()), crews).await;
        let query = json!({ "worker": { "agent": "a0001" } }).to_string();
        for _ in 0..4 {
            let frame = api.phone.request("crew.memberChoices", &query);
            api.conn.deliver(api.phone.device, &frame).await;
        }
        api.idle(Duration::from_secs(1)).await;
        assert_eq!(slow.asked.load(Ordering::SeqCst), 2);

        switches(&mut api, false, false, false).await;
        slow.answers.add_permits(4);
        let mut refused = 0;
        while refused < 4 {
            let (_, payload) = api.conn.next_data().await;
            let Some(Received::Message(Message::Response(response))) = api.phone.receive(&payload)
            else {
                continue;
            };
            let error = response.result.expect_err("no switch to send any more");
            assert_eq!(
                ApiError::from_remote(&error),
                ApiError::NotAllowed {
                    capability: PhoneCapability::Send
                }
            );
            refused += 1;
        }
    }
}
