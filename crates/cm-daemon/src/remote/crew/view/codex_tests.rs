//! An account's Codex at work in 協作: a phone given `codex` reads whose it is, apart from the
//! Claude of the same account. Any other reads its name and a worker it does not know, finds it
//! on no list of workers, and opens its conversations only in an account it hears of.

use std::path::PathBuf;
use std::sync::Arc;

use cm_chat_proto::ChatRef;
use cm_remote::api::{CrewQuotaSource, CrewWorkerKind, CrewWorkerRef};
use pretty_assertions::assert_eq;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use super::*;
use crate::crew::tests::{Fixture, fixture};
use crate::remote::testing::crew as sample;

const SESSION: &str = "0192f0c1-2345-7abc-8def-0123456789ef";

fn viewing(fixture: &Fixture, codex: bool) -> View {
    View {
        crew: Arc::clone(&fixture.crew),
        home: PathBuf::from(sample::HOME),
        claude: AccountModels::default(),
        crew2: true,
        crew3: true,
        crew4: true,
        codex,
    }
}

fn local<T: DeserializeOwned>(value: Value) -> T {
    serde_json::from_value(value).expect("as the crew has it")
}

/// `value` with the Codex of `account` wherever the sample has its Claude at work.
fn by_codex<T: Serialize + DeserializeOwned>(value: &T, account: &str) -> T {
    let text = serde_json::to_string(value).expect("JSON");
    let claude = format!(r#""worker":{{"account":"{}"}}"#, sample::ACCOUNT);
    assert!(text.contains(&claude), "{text}");
    let codex = format!(r#""worker":{{"codex":"{account}"}}"#);
    serde_json::from_str(&text.replace(&claude, &codex)).expect("as the crew has it")
}

/// The same account's two, each with what its five hours came to.
fn both() -> Vec<cm_proto::CrewWorker> {
    let mut worker = serde_json::to_value(sample::worker("ready")).expect("JSON");
    worker["windows"] = json!([{
        "window": "five_hour", "source": "agent_command", "usedPercent": 80,
        "observedAt": sample::AT,
    }]);
    let claude: cm_proto::CrewWorker = local(worker);
    let codex = by_codex(&claude, sample::ACCOUNT);
    vec![claude, codex]
}

#[tokio::test]
async fn whose_it_is_only_a_phone_with_codex_reads() {
    let fixture = fixture().await;
    let codex = CrewWorkerRef::Codex(sample::ACCOUNT.parse().expect("an id"));
    for (view, who) in [
        (viewing(&fixture, true), codex),
        (viewing(&fixture, false), CrewWorkerRef::Unknown),
    ] {
        let goal = view.goal(&by_codex(&sample::goal("o1a2b3"), sample::ACCOUNT));
        let lead = goal.lead.expect("a lead");
        assert_eq!((&lead.worker, lead.name.as_str()), (&who, "Work"));
        let waits_for = goal.waiting.and_then(|waiting| waiting.worker);
        assert_eq!(waits_for.expect("a worker").worker, who);

        let task = by_codex(
            &sample::task("t1a2b3", "working", "member"),
            sample::ACCOUNT,
        );
        let task = view.task(&task);
        assert_eq!((&task.worker, task.worker_name.as_str()), (&who, "Work"));

        let project = view.project(&by_codex(&sample::project(), sample::ACCOUNT));
        let card = &project.members[0];
        assert_eq!((&card.worker, card.worker_name.as_str()), (&who, "Work"));

        let mut lineup = by_codex(&sample::lineup(), sample::ACCOUNT);
        lineup.workers = both();
        let shown = view.lineup(&lineup).cards.remove(0);
        assert_eq!(
            (&shown.member.worker, shown.worker_name.as_str()),
            (&who, "Work")
        );
    }
}

#[tokio::test]
async fn a_list_of_workers_has_it_for_a_phone_with_codex_alone() {
    let fixture = fixture().await;
    let listed = |view: &View| {
        let workers = view.workers(&both()).into_iter();
        workers
            .map(|worker| (worker.kind, worker.standing.windows[0].source))
            .collect::<Vec<_>>()
    };
    let claude = (CrewWorkerKind::Account, Some(CrewQuotaSource::AgentCommand));
    let codex = (
        CrewWorkerKind::AccountCodex,
        Some(CrewQuotaSource::AccountCodex),
    );
    let (newer, older) = (viewing(&fixture, true), viewing(&fixture, false));
    assert_eq!(listed(&newer), [claude, codex]);
    assert_eq!(listed(&older), [claude]);

    let day = json!({
        "project": "g1a2b3", "day": "today", "from": sample::AT, "to": sample::AT,
        "merged": [], "returned": [], "working": [], "waiting": [], "boss": [],
        "quota": both().iter().map(|worker| json!({
            "worker": worker.worker, "name": worker.name, "windows": worker.windows,
        })).collect::<Vec<_>>(),
    });
    let day: cm_proto::CrewDigest = local(day);
    let used = |view: &View| {
        let quota = view.digest(&day).quota.into_iter();
        quota.map(|one| one.windows[0].source).collect::<Vec<_>>()
    };
    assert_eq!(used(&newer), [claude.1, codex.1]);
    assert_eq!(used(&older), [claude.1]);
}

/// Of an account with both, a phone without `codex` opens each as ever; it hears nothing of one
/// with Codex alone, and could only be refused there.
#[tokio::test]
async fn its_conversations_open_where_the_phone_hears_of_the_account() {
    let mut fixture = fixture().await;
    for (has_claude, codex, opens) in [
        (true, true, true),
        (true, false, true),
        (false, true, true),
        (false, false, false),
    ] {
        fixture.account_has(has_claude, true).await;
        let account = account(fixture.account()).to_string();
        let view = viewing(&fixture, codex);
        let mut goal = by_codex(&sample::goal("o1a2b3"), &account);
        let mut task = by_codex(&sample::task("t1a2b3", "working", "member"), &account);
        (goal.session, task.session) = (Some(SESSION.into()), Some(SESSION.into()));
        let said = format!("Claude {has_claude}, codex {codex}");
        let recorded = [view.goal(&goal).chat, view.task(&task).chat];
        assert_eq!(recorded.map(|chat| chat.is_some()), [opens; 2], "{said}");

        let chat = ChatRef {
            instance: account.parse().expect("an id"),
            session: SESSION.into(),
        };
        (goal.chat, task.chat) = (Some(chat.clone()), Some(chat));
        let (goal, task) = (view.goal(&goal), view.task(&task));
        let running = [
            (goal.chat.is_some(), goal.is_chat_live),
            (task.chat.is_some(), task.is_chat_live),
        ];
        assert_eq!(running, [(opens, opens); 2], "{said}");
    }
}
