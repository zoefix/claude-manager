use jiff::Timestamp;

use super::*;
use crate::TeamQuotaRecord;
use crate::engines::tests::account;

const GONE: &str = "0f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";
const KEPT: &str = "1c8d7a3f-9e2b-4d4c-8f60-2b3c4d5e6f70";
const CHILD: &str = "2d9e8b40-af3c-4e5d-9071-3c4d5e6f7081";

fn titles(store: &Store, instance: InstanceId) -> Vec<String> {
    let labels = store.conversation_labels(instance).unwrap();
    labels.into_iter().map(|label| label.session).collect()
}

#[test]
fn claude_goes_with_its_own_conversations_and_nothing_else() {
    let mut store = Store::open_in_memory().unwrap();
    let id = account(&mut store).id;
    let now = Timestamp::UNIX_EPOCH;
    store.save_engine_sign_ins(id, "{}").unwrap();
    let reading = TeamQuotaRecord {
        instance: id,
        kind: "five_hour".into(),
        used_percent: Some(40),
        resets_at: None,
        is_limited: false,
        observed_at: now,
    };
    store.save_team_quota(&reading).unwrap();
    for session in [GONE, KEPT] {
        store
            .set_conversation_title(id, session, Some("Fix the login"), now)
            .unwrap();
        store
            .save_conversation_engine(id, session, Some("cli"))
            .unwrap();
        store
            .save_last_conversation_engine(id, session, "cli")
            .unwrap();
    }
    for (session, parent) in [(CHILD, GONE), (KEPT, CHILD)] {
        store
            .link_conversation(id, session, parent, None, now)
            .unwrap();
    }

    store.forget_claude(id, &[GONE.to_owned()]).unwrap();

    assert!(store.engine_sign_ins().unwrap().is_empty());
    assert!(store.team_quota().unwrap().is_empty());
    assert_eq!(titles(&store, id), [KEPT]);
    assert_eq!(store.conversation_engine(id, GONE).unwrap(), None);
    assert_eq!(store.last_conversation_engine(id, GONE).unwrap(), None);
    assert!(store.conversation_engine(id, KEPT).unwrap().is_some());
    assert!(store.last_conversation_engine(id, KEPT).unwrap().is_some());
    let links = store.conversation_links(id).unwrap();
    assert_eq!(links.len(), 1);
    assert_eq!((&*links[0].session, &*links[0].parent), (KEPT, CHILD));
}

#[test]
fn another_accounts_are_left_alone() {
    let mut store = Store::open_in_memory().unwrap();
    let first = account(&mut store).id;
    let other = crate::engines::tests::named(&mut store, "other").id;
    for id in [first, other] {
        store.save_engine_sign_ins(id, "{}").unwrap();
        store
            .set_conversation_title(id, GONE, Some("Shared"), Timestamp::UNIX_EPOCH)
            .unwrap();
    }

    store.forget_claude(first, &[GONE.to_owned()]).unwrap();

    assert!(titles(&store, first).is_empty());
    assert_eq!(titles(&store, other), [GONE]);
    assert_eq!(store.engine_sign_ins().unwrap().len(), 1);
}
