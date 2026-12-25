use cm_model::{Environment, InstanceName, Locale, Resources, Timezone};

use super::*;
use crate::NewInstanceRecord;

const FIRST: &str = "0b7c6f2e-8d1a-4c3b-9e5f-1a2b3c4d5e6f";
const SECOND: &str = "1c8d7a3f-9e2b-4d4c-8f60-2b3c4d5e6f70";
const THIRD: &str = "2d9e8b40-af3c-4e5d-9071-3c4d5e6f7081";

fn account(store: &mut Store, name: &str) -> InstanceId {
    let id = InstanceId::generate();
    store
        .create_instance(NewInstanceRecord {
            id,
            name: InstanceName::parse(name).unwrap(),
            color: None,
            proxy_id: None,
            environment: Environment {
                timezone: Timezone::utc(),
                locale: Locale::parse("en_US.UTF-8").unwrap(),
            },
            resources: Resources::DEFAULT,
            hardware: crate::fixture_hardware(),
            share_sessions: false,
            sync_host_sessions: false,
            claude_version: None,
            disk_location: None,
            has_claude: true,
            has_codex: false,
            created_at: Timestamp::UNIX_EPOCH,
        })
        .unwrap();
    id
}

fn at(millis: i64) -> Timestamp {
    Timestamp::from_millisecond(millis).unwrap()
}

#[test]
fn titles_are_kept_per_account_and_go_when_cleared() {
    let mut store = Store::open_in_memory().unwrap();
    let work = account(&mut store, "Work");
    let home = account(&mut store, "Home");
    store
        .set_conversation_title(work, FIRST, Some("Fix the login"), at(1))
        .unwrap();
    assert_eq!(
        store.conversation_labels(work).unwrap(),
        [ConversationLabelRecord {
            session: FIRST.into(),
            title: Some("Fix the login".into()),
            pinned_at: None,
        }]
    );
    assert!(store.conversation_labels(home).unwrap().is_empty());

    store
        .set_conversation_title(work, FIRST, None, at(2))
        .unwrap();
    assert!(store.conversation_labels(work).unwrap().is_empty());
}

#[test]
fn pinned_conversations_come_first_in_the_order_they_were_pinned() {
    let mut store = Store::open_in_memory().unwrap();
    let work = account(&mut store, "Work");
    store
        .set_conversation_title(work, FIRST, Some("Named only"), at(1))
        .unwrap();
    store
        .set_conversation_pinned(work, THIRD, true, at(10))
        .unwrap();
    store
        .set_conversation_pinned(work, SECOND, true, at(20))
        .unwrap();
    // Pinning again keeps its place.
    store
        .set_conversation_pinned(work, THIRD, true, at(30))
        .unwrap();
    let sessions: Vec<_> = store
        .conversation_labels(work)
        .unwrap()
        .into_iter()
        .map(|label| (label.session, label.pinned_at))
        .collect();
    assert_eq!(
        sessions,
        [
            (THIRD.to_owned(), Some(at(10))),
            (SECOND.to_owned(), Some(at(20))),
            (FIRST.to_owned(), None),
        ]
    );

    store
        .set_conversation_pinned(work, THIRD, false, at(40))
        .unwrap();
    store
        .set_conversation_title(work, SECOND, Some("Kept"), at(41))
        .unwrap();
    store
        .set_conversation_pinned(work, SECOND, false, at(42))
        .unwrap();
    let left = store.conversation_labels(work).unwrap();
    assert_eq!(left.len(), 2, "{left:?}");
    assert!(left.iter().all(|label| label.pinned_at.is_none()));
    assert!(
        left.iter()
            .any(|label| label.title.as_deref() == Some("Kept"))
    );
}

#[test]
fn pins_made_in_the_same_instant_keep_their_order() {
    let mut store = Store::open_in_memory().unwrap();
    let work = account(&mut store, "Work");
    for session in [THIRD, FIRST, SECOND] {
        store
            .set_conversation_pinned(work, session, true, at(5))
            .unwrap();
    }
    let order: Vec<_> = store
        .conversation_labels(work)
        .unwrap()
        .into_iter()
        .map(|label| label.session)
        .collect();
    assert_eq!(order, [THIRD, FIRST, SECOND]);
}

#[test]
fn labels_survive_reopening_and_go_with_their_account() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("state.db");
    let mut store = Store::open(&path).unwrap();
    let work = account(&mut store, "Work");
    store
        .set_conversation_title(work, FIRST, Some("Release notes"), at(1))
        .unwrap();
    store
        .set_conversation_pinned(work, FIRST, true, at(2))
        .unwrap();
    drop(store);

    let mut store = Store::open(&path).unwrap();
    assert_eq!(
        store.conversation_labels(work).unwrap(),
        [ConversationLabelRecord {
            session: FIRST.into(),
            title: Some("Release notes".into()),
            pinned_at: Some(at(2)),
        }]
    );
    store.delete_instance(work, false).unwrap();
    assert!(store.conversation_labels(work).unwrap().is_empty());
}

#[test]
fn forgetting_removes_only_that_conversation() {
    let mut store = Store::open_in_memory().unwrap();
    let work = account(&mut store, "Work");
    store
        .set_conversation_title(work, FIRST, Some("One"), at(1))
        .unwrap();
    store
        .set_conversation_pinned(work, SECOND, true, at(2))
        .unwrap();
    assert!(store.forget_conversation(work, FIRST).unwrap());
    assert!(!store.forget_conversation(work, FIRST).unwrap());
    let left = store.conversation_labels(work).unwrap();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].session, SECOND);
}

#[test]
fn unknown_accounts_and_too_many_labels_are_refused() {
    let mut store = Store::open_in_memory().unwrap();
    let stranger = InstanceId::generate();
    assert!(matches!(
        store.set_conversation_title(stranger, FIRST, Some("x"), at(1)),
        Err(StoreError::NotFound { .. })
    ));
    let work = account(&mut store, "Work");
    for index in 0..MAX_CONVERSATION_LABELS {
        store
            .set_conversation_pinned(work, &format!("s{index}"), true, at(1))
            .unwrap();
    }
    assert!(matches!(
        store.set_conversation_title(work, FIRST, Some("one more"), at(2)),
        Err(StoreError::ConversationLabelLimit)
    ));
    // A label that exists can still change, and clearing one makes room.
    store
        .set_conversation_title(work, "s0", Some("renamed"), at(3))
        .unwrap();
    store
        .set_conversation_pinned(work, "s1", false, at(4))
        .unwrap();
    store
        .set_conversation_title(work, FIRST, Some("fits now"), at(5))
        .unwrap();
}

#[test]
fn a_label_goes_along_when_its_conversation_goes_by_another_id() {
    let mut store = Store::open_in_memory().unwrap();
    let work = account(&mut store, "Work");
    let home = account(&mut store, "Home");
    for id in [work, home] {
        store
            .set_conversation_title(id, FIRST, Some("Fix the login"), at(1))
            .unwrap();
    }
    store
        .set_conversation_pinned(work, FIRST, true, at(2))
        .unwrap();
    store
        .set_conversation_pinned(work, THIRD, true, at(3))
        .unwrap();
    assert!(
        store
            .carry_conversation_label(work, FIRST, SECOND, at(4))
            .unwrap()
    );
    // It keeps its place among those that are pinned.
    let pinned = |session: &str, title: Option<&str>, millis| ConversationLabelRecord {
        session: session.into(),
        title: title.map(str::to_owned),
        pinned_at: Some(at(millis)),
    };
    assert_eq!(
        store.conversation_labels(work).unwrap(),
        [
            pinned(SECOND, Some("Fix the login"), 2),
            pinned(THIRD, None, 3)
        ]
    );
    assert!(
        !store
            .carry_conversation_label(work, FIRST, SECOND, at(5))
            .unwrap(),
        "nothing is left of it"
    );
    assert_eq!(store.conversation_labels(home).unwrap()[0].session, FIRST);
}

#[test]
fn what_the_other_id_was_given_already_stays() {
    let mut store = Store::open_in_memory().unwrap();
    let work = account(&mut store, "Work");
    store
        .set_conversation_title(work, FIRST, Some("Before"), at(1))
        .unwrap();
    store
        .set_conversation_pinned(work, FIRST, true, at(2))
        .unwrap();
    store
        .set_conversation_title(work, SECOND, Some("Since"), at(3))
        .unwrap();
    assert!(
        store
            .carry_conversation_label(work, FIRST, SECOND, at(4))
            .unwrap()
    );
    assert_eq!(
        store.conversation_labels(work).unwrap(),
        [ConversationLabelRecord {
            session: SECOND.into(),
            title: Some("Since".into()),
            pinned_at: Some(at(2)),
        }]
    );
}
