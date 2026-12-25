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

fn paths(projects: &[&str]) -> Vec<String> {
    projects
        .iter()
        .map(|project| (*project).to_owned())
        .collect()
}

#[test]
fn the_order_is_replaced_whole_and_an_empty_one_forgets_it() {
    let mut store = Store::open_in_memory().unwrap();
    let work = account(&mut store, "Work");
    let home = account(&mut store, "Home");
    assert!(store.conversation_project_order(work).unwrap().is_empty());

    let order = paths(&["/Users/me/b", "/Users/me/a", "/home/zoe/c"]);
    assert!(store.set_conversation_project_order(work, &order).unwrap());
    assert_eq!(store.conversation_project_order(work).unwrap(), order);
    assert!(
        !store.set_conversation_project_order(work, &order).unwrap(),
        "the same order changes nothing"
    );
    assert!(store.conversation_project_order(home).unwrap().is_empty());

    let shorter = paths(&["/Users/me/a"]);
    assert!(
        store
            .set_conversation_project_order(work, &shorter)
            .unwrap()
    );
    assert_eq!(store.conversation_project_order(work).unwrap(), shorter);
    assert!(store.set_conversation_project_order(work, &[]).unwrap());
    assert!(store.conversation_project_order(work).unwrap().is_empty());

    let twice = paths(&["/a", "/a"]);
    assert!(store.set_conversation_project_order(work, &twice).is_err());
    assert!(
        store.conversation_project_order(work).unwrap().is_empty(),
        "nothing of a refused order is kept"
    );
    let nobody = InstanceId::generate();
    assert!(matches!(
        store.set_conversation_project_order(nobody, &shorter),
        Err(StoreError::NotFound { .. })
    ));
}

#[test]
fn a_link_is_replaced_and_says_whether_it_changed() {
    let mut store = Store::open_in_memory().unwrap();
    let work = account(&mut store, "Work");
    assert!(
        store
            .link_conversation(work, SECOND, FIRST, Some("Review"), at(1))
            .unwrap()
    );
    assert!(
        !store
            .link_conversation(work, SECOND, FIRST, Some("Review"), at(2))
            .unwrap()
    );
    assert!(
        store
            .link_conversation(work, THIRD, FIRST, None, at(3))
            .unwrap()
    );
    assert_eq!(
        store.conversation_links(work).unwrap(),
        [
            ConversationLinkRecord {
                session: THIRD.into(),
                parent: FIRST.into(),
                title: None,
                linked_at: at(3),
            },
            ConversationLinkRecord {
                session: SECOND.into(),
                parent: FIRST.into(),
                title: Some("Review".into()),
                linked_at: at(1),
            }
        ]
    );
    assert!(
        store
            .link_conversation(work, SECOND, THIRD, Some("Review"), at(4))
            .unwrap(),
        "a new parent replaces the old one"
    );
    assert_eq!(store.conversation_links(work).unwrap()[0].parent, THIRD);
    assert!(store.unlink_conversation(work, SECOND).unwrap());
    assert!(!store.unlink_conversation(work, SECOND).unwrap());
    assert!(
        store
            .link_conversation(work, FIRST, FIRST, None, at(5))
            .is_err(),
        "never to itself"
    );
    assert!(matches!(
        store.link_conversation(InstanceId::generate(), SECOND, FIRST, None, at(6)),
        Err(StoreError::NotFound { .. })
    ));
}

#[test]
fn a_gone_conversation_takes_its_links_both_ways() {
    let mut store = Store::open_in_memory().unwrap();
    let work = account(&mut store, "Work");
    let home = account(&mut store, "Home");
    store
        .link_conversation(work, SECOND, FIRST, None, at(1))
        .unwrap();
    store
        .link_conversation(work, THIRD, SECOND, None, at(2))
        .unwrap();
    store
        .link_conversation(home, THIRD, SECOND, None, at(2))
        .unwrap();
    assert!(store.forget_conversation_links(work, SECOND).unwrap());
    assert!(store.conversation_links(work).unwrap().is_empty());
    assert_eq!(store.conversation_links(home).unwrap().len(), 1);
    assert!(!store.forget_conversation_links(work, SECOND).unwrap());
}

#[test]
fn only_the_newest_links_are_kept() {
    let mut store = Store::open_in_memory().unwrap();
    let work = account(&mut store, "Work");
    let session = |index: usize| format!("00000000-0000-4000-8000-{index:012}");
    for index in 0..=MAX_CONVERSATION_LINKS {
        let millis = i64::try_from(index).unwrap();
        store
            .link_conversation(work, &session(index + 1), FIRST, None, at(millis))
            .unwrap();
    }
    let links = store.conversation_links(work).unwrap();
    assert_eq!(links.len(), MAX_CONVERSATION_LINKS);
    assert!(
        !links.iter().any(|link| link.session == session(1)),
        "the oldest went"
    );
    assert_eq!(links[0].session, session(MAX_CONVERSATION_LINKS + 1));
}

#[test]
fn everything_goes_with_the_account() {
    let mut store = Store::open_in_memory().unwrap();
    let work = account(&mut store, "Work");
    store
        .set_conversation_project_order(work, &paths(&["/a"]))
        .unwrap();
    store
        .link_conversation(work, SECOND, FIRST, None, at(1))
        .unwrap();
    store.delete_instance(work, false).unwrap();
    assert!(store.conversation_project_order(work).unwrap().is_empty());
    assert!(store.conversation_links(work).unwrap().is_empty());
}
