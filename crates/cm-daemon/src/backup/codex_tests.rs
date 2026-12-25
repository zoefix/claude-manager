//! Which of Claude and Codex an account has, in backups: it comes back with the same, and a restore
//! takes neither from an account that is here.
#![allow(clippy::unwrap_used)]

use std::collections::{BTreeMap, HashMap};

use cm_model::{Instance, InstanceId, InstanceName};
use cm_platform::MemoryStore;
use cm_store::Store;
use jiff::Timestamp;
use serde_json::{Value, json};

use super::{Payload, Settings};
use crate::backup::apply::{apply, backup_settings};
use crate::backup::error::BackupError;
use crate::backup::fixtures::{decode_value, json_of, payload, settings};

/// Whether an account has Claude, and whether it has Codex.
type Has = (bool, bool);

const CLAUDE: Has = (true, false);
const CODEX: Has = (false, true);
const BOTH: Has = (true, true);

fn saved(settings: Settings) -> Value {
    let backup = Payload::new(
        settings,
        BTreeMap::new(),
        BTreeMap::new(),
        Timestamp::UNIX_EPOCH,
    );
    json_of(&backup.unwrap())
}

/// A backup of the usual account, which has these.
fn backup_of(has: Has) -> Value {
    let mut settings = settings();
    let account = &mut settings.instances[0];
    (account.has_claude, account.has_codex) = has;
    saved(settings)
}

/// Restores a backup of one account; returns that as it is stored now, and what it has as the
/// restore reports it.
fn restore(store: &mut Store, json: &Value) -> (Instance, Has) {
    let (secrets, scans) = (MemoryStore::new(), HashMap::new());
    let backup = decode_value(json).unwrap();
    let applied = apply(store, &secrets, &backup, &scans, Timestamp::UNIX_EPOCH).unwrap();
    let mut applied = applied.unwrap();
    let told = &applied.report.accounts[0];
    let told = (told.has_claude, told.has_codex);
    (applied.instances.remove(0), told)
}

fn has(instance: &Instance) -> Has {
    (instance.has_claude, instance.has_codex)
}

#[test]
fn only_an_account_with_codex_alone_needs_a_newer_app() {
    let (yes, no) = (Some(json!(true)), Some(json!(false)));
    for (accounts, version, keys) in [
        (CLAUDE, 1, [None, None]),
        (BOTH, 1, [None, yes.clone()]),
        (CODEX, 5, [no, yes]),
    ] {
        let json = backup_of(accounts);
        assert_eq!(json["version"], version, "{accounts:?}");
        let said = ["hasClaude", "hasCodex"].map(|key| json["instances"][0].get(key).cloned());
        assert_eq!(said, keys, "{accounts:?}");
        let summary = decode_value(&json).unwrap().summary();
        let told = &summary.accounts[0];
        assert_eq!((told.has_claude, told.has_codex), accounts);
    }
}

#[test]
fn one_among_others_is_enough_for_that() {
    let mut settings = settings();
    let mut alone = settings.instances[0].clone();
    alone.id = InstanceId::generate();
    alone.slot = settings.next_slot;
    alone.name = InstanceName::parse("Alone").unwrap();
    (alone.has_claude, alone.has_codex) = CODEX;
    settings.next_slot = alone.slot.next().unwrap();
    settings.instances.push(alone);
    let json = saved(settings);
    assert_eq!(json["version"], 5);
    decode_value(&json).unwrap();
}

#[test]
fn an_account_comes_back_with_what_it_had() {
    for accounts in [CLAUDE, CODEX, BOTH] {
        let mut store = Store::open_in_memory().unwrap();
        let (account, told) = restore(&mut store, &backup_of(accounts));
        assert_eq!((has(&account), told), (accounts, accounts));

        let again = saved(backup_settings(&store).unwrap());
        let (account, _) = restore(&mut store, &again);
        assert_eq!(has(&account), accounts);
    }
}

#[test]
fn a_restore_adds_to_an_account_and_takes_neither_from_it() {
    for (here, backup, after) in [
        (CLAUDE, BOTH, BOTH),
        (CLAUDE, CODEX, BOTH),
        (CODEX, CLAUDE, BOTH),
        (CODEX, CODEX, CODEX),
        (BOTH, CLAUDE, BOTH),
        (BOTH, CODEX, BOTH),
    ] {
        let mut store = Store::open_in_memory().unwrap();
        let (account, _) = restore(&mut store, &backup_of(here));
        let mut later = backup_of(backup);
        later["instances"][0]["id"] = json!(account.id);
        later["folders"] = json!([]);
        let (account, told) = restore(&mut store, &later);
        assert_eq!((has(&account), told), (after, after), "{here:?} {backup:?}");
    }
}

/// Such as one of 0.1.71, which knows of no Codex.
#[test]
fn an_older_backup_has_accounts_with_claude_and_takes_no_codex_away() {
    let older = json_of(&payload());
    let account = older["instances"][0].as_object().unwrap();
    assert!(!account.contains_key("hasClaude") && !account.contains_key("hasCodex"));

    let mut store = Store::open_in_memory().unwrap();
    let (restored, _) = restore(&mut store, &older);
    assert_eq!(has(&restored), CLAUDE);
    store
        .set_has_codex(restored.id, true, Timestamp::UNIX_EPOCH)
        .unwrap();
    let (restored, _) = restore(&mut store, &older);
    assert_eq!(has(&restored), BOTH);
}

#[test]
fn an_account_with_neither_or_in_too_old_a_version_is_damage() {
    let mut neither = backup_of(CODEX);
    neither["instances"][0]["hasCodex"] = json!(false);
    let mut too_old = backup_of(CODEX);
    too_old["version"] = json!(4);
    for json in [neither, too_old] {
        assert!(matches!(decode_value(&json), Err(BackupError::Corrupt(_))));
    }
}
