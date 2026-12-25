use pretty_assertions::assert_eq;

use super::super::crew::PushCrewNeed;
use super::super::envelope::push_collapse_id;
use super::super::frame::PADDING_BLOCK;
use super::*;
use crate::api::{NotificationKind, NotificationPrefs, PhoneCapabilities, SeenDigest};
use crate::push::limits::SERVER_PAYLOAD_LIMIT;
use crate::push::{PushKey, PushKeyRing, PushKind, PushNotification, PushTarget, PushTrigger};

const COMPUTER_ID: ComputerId = ComputerId::from_bytes([1; 16]);
const TAG: &str = "Qm9vazEyMzQ1Njc4OTAx";

fn build_as(
    trigger: PushTrigger<'_>,
    title: &str,
    prefs: &NotificationPrefs,
    capabilities: &PhoneCapabilities,
) -> Option<PushMessage> {
    let target = PushTarget {
        computer: COMPUTER_ID,
        account: [0; 16],
        conversation: None,
        provider: Provider::Claude,
        title,
        collapse_tag: TAG,
        created_at_millis: 1,
        capabilities,
    };
    PushMessage::build(trigger, &target, prefs, |message, _| {
        format!("{:?} · {:?}", message.kind, message.detail.is_some())
    })
    .unwrap()
}

fn build(trigger: PushTrigger<'_>, prefs: &NotificationPrefs) -> Option<PushMessage> {
    build_as(trigger, "登入表單", prefs, &PhoneCapabilities::default())
}

fn task<'a>(question: Option<&'a str>, member: &'a str) -> PushTrigger<'a> {
    PushTrigger::CrewTask {
        project: "g1a2b3",
        goal: "o1a2b3",
        task: "t4k2az",
        member,
        need: PushCrewNeed::Question,
        question,
    }
}

fn every_kind() -> Vec<PushMessage> {
    let prefs = NotificationPrefs::new("en");
    [
        task(Some("用 A 還是 B？\n第二行"), "前端"),
        PushTrigger::CrewGoal {
            project: "g1a2b3",
            goal: "o1a2b3",
            need: PushCrewNeed::AskFirst,
        },
        PushTrigger::CrewWorker {
            need: PushCrewNeed::SignedOut,
        },
        PushTrigger::CrewReply {
            project: "g1a2b3",
            goal: "o1a2b3",
            summary: Some("做完了"),
        },
    ]
    .into_iter()
    .map(|trigger| build(trigger, &prefs).unwrap())
    .collect()
}

#[test]
fn each_kind_reads_back_as_it_was_built() {
    let key = PushKey::generate().unwrap();
    let mut ring = PushKeyRing::new(PushKey::from_bytes(key.as_bytes()).unwrap());
    for message in every_kind() {
        assert!(message.kind.is_crew());
        let sealed = message.seal(&key).unwrap();
        assert!(sealed.len() <= SERVER_PAYLOAD_LIMIT);
        assert_eq!(ring.open_message(&sealed).unwrap(), message);
    }
    let asked = &every_kind()[0];
    let crew = asked.crew.as_ref().unwrap();
    assert_eq!(crew.task.as_deref(), Some("t4k2az"));
    assert_eq!(crew.goal.as_deref(), Some("o1a2b3"));
    assert_eq!(crew.member.as_ref().unwrap().text, "前端");
    assert_eq!(crew.need, Some(PushCrewNeed::Question));
    assert_eq!(asked.title.text, "登入表單");
    assert!(matches!(
        &asked.detail,
        Some(PushMessageDetail::Question { count: 1, first }) if first.text == "用 A 還是 B？ 第二行"
    ));
    assert!(asked.actions.is_empty(), "a task is answered in the app");
}

/// A phone that reads only the eight fields, and one of before 協作, show the title and the
/// line the computer wrote.
#[test]
fn an_older_phone_reads_another_kind_with_its_title_and_line() {
    for (message, code) in every_kind().into_iter().zip(7..) {
        let older = PushNotification::decode(&message.encode().unwrap()).unwrap();
        assert_eq!(older.kind, PushKind::Other(code));
        assert_eq!(older.title, message.title.text);
        assert_eq!(older.body, message.fallback);
        let label = SeenDigest::of(&message);
        let mut other = message.clone();
        other.kind = PushMessageKind::Other(code);
        assert_eq!(label, SeenDigest::of(&other), "the same to both");
    }
}

#[test]
fn the_phones_preferences_and_switches_decide() {
    let mut quiet = NotificationPrefs::new("en");
    quiet.is_detailed = false;
    let message = build(task(Some("secret?"), "前端"), &quiet).unwrap();
    assert_eq!(message.detail, None, "a question is detail");
    assert!(message.crew.is_some());
    let mut only_finished = NotificationPrefs::new("en");
    only_finished.kinds = vec![NotificationKind::Finished];
    assert_eq!(build(task(None, "前端"), &only_finished), None);
    let reply = PushTrigger::CrewReply {
        project: "g1a2b3",
        goal: "o1a2b3",
        summary: None,
    };
    assert!(build(reply, &only_finished).is_some());
    let mut only_needs = NotificationPrefs::new("en");
    only_needs.kinds = vec![NotificationKind::NeedsYou];
    assert_eq!(build(reply, &only_needs), None);
    let blind = PhoneCapabilities::none();
    assert_eq!(
        build_as(
            task(None, "前端"),
            "x",
            &NotificationPrefs::new("en"),
            &blind
        ),
        None
    );
}

#[test]
fn the_longest_words_fit() {
    let long = "漢".repeat(2000);
    let message = build_as(
        task(Some(&long), &long),
        &long,
        &NotificationPrefs::new("en"),
        &PhoneCapabilities::default(),
    )
    .unwrap();
    assert!(message.title.is_cut);
    assert!(
        message
            .crew
            .as_ref()
            .unwrap()
            .member
            .as_ref()
            .unwrap()
            .is_cut
    );
    let plain = message.encode().unwrap();
    assert!(plain.len() <= MAX_PADDED_LEN && plain.len().is_multiple_of(PADDING_BLOCK));
    assert_eq!(PushMessage::decode(&plain).unwrap(), message);
}

#[test]
fn what_does_not_belong_together_is_not_sealed() {
    let sound = every_kind().remove(0);
    let mut nameless = sound.clone();
    nameless.crew = None;
    assert!(nameless.encode().is_err());
    let mut taskless = sound.clone();
    taskless.crew.as_mut().unwrap().task = None;
    assert!(taskless.encode().is_err());
    let mut path = sound.clone();
    path.crew.as_mut().unwrap().goal = Some("../x".to_owned());
    assert!(path.encode().is_err());
    let mut known = sound.clone();
    known.crew.as_mut().unwrap().need = Some(PushCrewNeed::Other(1));
    assert!(known.encode().is_err());
    let mut finished = sound.clone();
    finished.kind = PushMessageKind::Finished;
    finished.detail = None;
    assert!(finished.encode().is_err(), "another kind names no task");
    let mut newer = sound;
    newer.crew.as_mut().unwrap().need = Some(PushCrewNeed::Other(200));
    let read = PushMessage::decode(&newer.encode().unwrap()).unwrap();
    assert_eq!(read.crew.unwrap().need, Some(PushCrewNeed::Other(200)));
}

#[test]
fn a_withdrawal_takes_one_of_the_crews_down() {
    let withdraw = build(PushTrigger::Withdraw, &NotificationPrefs::new("en")).unwrap();
    assert_eq!(withdraw.crew, None);
    assert_eq!(
        withdraw.collapse_id,
        push_collapse_id(&COMPUTER_ID, TAG).unwrap()
    );
    assert!(withdraw.encode().is_ok());
}

/// The needs of the third version follow the others in number; an older phone reads each as a
/// need it does not know.
#[test]
fn the_needs_of_the_third_version_keep_their_numbers() {
    let sound = every_kind().remove(1);
    let newer = [
        PushCrewNeed::NewGoal,
        PushCrewNeed::AskDueSoon,
        PushCrewNeed::AskOverdue,
        PushCrewNeed::Card,
        PushCrewNeed::Report,
        PushCrewNeed::Lineup,
        // `crew4`.
        PushCrewNeed::Thread,
    ];
    for (need, code) in newer.into_iter().zip(15u8..) {
        let mut message = sound.clone();
        message.crew.as_mut().unwrap().need = Some(need);
        let read = PushMessage::decode(&message.encode().unwrap()).unwrap();
        assert_eq!(read.crew.unwrap().need, Some(need));
        let mut older = sound.clone();
        older.crew.as_mut().unwrap().need = Some(PushCrewNeed::Other(code));
        assert!(older.encode().is_err(), "{code} is {need:?}'s");
    }
    let mut next = sound;
    next.crew.as_mut().unwrap().need = Some(PushCrewNeed::Other(22));
    let read = PushMessage::decode(&next.encode().unwrap()).unwrap();
    assert_eq!(read.crew.unwrap().need, Some(PushCrewNeed::Other(22)));
}
