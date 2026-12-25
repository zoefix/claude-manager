use cm_model::{ClaudeEngineSetting, Instance};
use cm_model::{Environment, InstanceName, Locale, Resources, Timezone};
use jiff::Timestamp;

use super::*;
use crate::NewInstanceRecord;

const SESSION: &str = "0f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";

pub(crate) fn account(store: &mut Store) -> Instance {
    named(store, "work")
}

pub(crate) fn named(store: &mut Store, name: &str) -> Instance {
    store
        .create_instance(NewInstanceRecord {
            id: InstanceId::generate(),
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
        .unwrap()
}

#[test]
fn an_account_follows_auto_until_it_is_set() {
    let mut store = Store::open_in_memory().unwrap();
    let mut instance = account(&mut store);
    assert_eq!(instance.engine, ClaudeEngineSetting::Auto);
    instance.engine = ClaudeEngineSetting::Desktop;
    store.update_instance(&instance).unwrap();
    assert_eq!(
        store.instance(instance.id).unwrap().unwrap().engine,
        ClaudeEngineSetting::Desktop
    );
}

#[test]
fn what_was_seen_and_chosen_goes_with_its_account() {
    let mut store = Store::open_in_memory().unwrap();
    let instance = account(&mut store);
    store.save_engine_sign_ins(instance.id, "{}").unwrap();
    store
        .save_engine_sign_ins(instance.id, r#"{"a":1}"#)
        .unwrap();
    assert_eq!(
        store.engine_sign_ins().unwrap(),
        HashMap::from([(instance.id, r#"{"a":1}"#.to_owned())])
    );
    let choose = |store: &mut Store, engine: Option<&str>| {
        store
            .save_conversation_engine(instance.id, SESSION, engine)
            .unwrap();
        store.conversation_engine(instance.id, SESSION).unwrap()
    };
    assert_eq!(
        choose(&mut store, Some("desktop")).as_deref(),
        Some("desktop")
    );
    assert_eq!(choose(&mut store, Some("cli")).as_deref(), Some("cli"));
    assert_eq!(choose(&mut store, None), None);
    choose(&mut store, Some("desktop"));
    store.delete_instance(instance.id, false).unwrap();
    assert!(store.engine_sign_ins().unwrap().is_empty());
    assert_eq!(
        store.conversation_engine(instance.id, SESSION).unwrap(),
        None
    );
    // An account deleted meanwhile keeps nothing and fails nothing.
    store.save_engine_sign_ins(instance.id, "{}").unwrap();
    store
        .save_conversation_engine(instance.id, SESSION, Some("cli"))
        .unwrap();
    assert!(store.engine_sign_ins().unwrap().is_empty());
}

#[test]
fn a_deleted_conversation_leaves_no_engine_under_any_account() {
    let mut store = Store::open_in_memory().unwrap();
    let (one, other) = (account(&mut store), named(&mut store, "home"));
    for instance in [one.id, other.id] {
        store
            .save_conversation_engine(instance, SESSION, Some("desktop"))
            .unwrap();
        store
            .save_last_conversation_engine(instance, SESSION, "cli")
            .unwrap();
    }
    assert_eq!(
        store.last_conversation_engine(one.id, SESSION).unwrap(),
        Some("cli".to_owned())
    );
    store.forget_conversation(one.id, SESSION).unwrap();
    for instance in [one.id, other.id] {
        assert_eq!(store.conversation_engine(instance, SESSION).unwrap(), None);
        assert_eq!(
            store.last_conversation_engine(instance, SESSION).unwrap(),
            None
        );
    }
}

#[test]
fn a_sign_in_to_be_verified_is_kept_until_it_is() {
    let mut store = Store::open_in_memory().unwrap();
    let instance = account(&mut store);
    store
        .save_unverified_engine(instance.id, Some("desk@example.com"))
        .unwrap();
    assert_eq!(
        store.unverified_engines().unwrap(),
        HashMap::from([(instance.id, "desk@example.com".to_owned())])
    );
    store.save_unverified_engine(instance.id, None).unwrap();
    assert!(store.unverified_engines().unwrap().is_empty());
}

#[test]
fn what_was_asked_of_an_account_is_replaced_whole_and_goes_with_it() {
    let mut store = Store::open_in_memory().unwrap();
    let (one, other) = (account(&mut store), named(&mut store, "home"));
    let offer = |email: Option<&str>, is_declined| EngineOfferRecord {
        email: email.map(str::to_owned),
        is_declined,
    };
    let asked = [
        offer(None, true),
        offer(Some("desk@example.com"), true),
        offer(Some("studio@example.com"), false),
    ];
    store.save_engine_offers(one.id, &asked).unwrap();
    store
        .save_engine_offers(other.id, &[offer(None, false)])
        .unwrap();
    assert_eq!(
        store.engine_offers().unwrap(),
        HashMap::from([
            (one.id, asked.to_vec()),
            (other.id, vec![offer(None, false)])
        ])
    );
    let answered = [offer(Some("studio@example.com"), true)];
    store.save_engine_offers(one.id, &answered).unwrap();
    store.save_engine_offers(other.id, &[]).unwrap();
    assert_eq!(
        store.engine_offers().unwrap(),
        HashMap::from([(one.id, answered.to_vec())])
    );
    store.delete_instance(one.id, false).unwrap();
    // An account deleted meanwhile keeps nothing and fails nothing.
    store.save_engine_offers(one.id, &answered).unwrap();
    assert!(store.engine_offers().unwrap().is_empty());
}
