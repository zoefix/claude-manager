use pretty_assertions::assert_eq;

use super::*;
use crate::crew_tasks::tests::{at, task, with_goal};

fn with_task() -> (tempfile::TempDir, Store) {
    let (dir, mut store, _) = with_goal();
    store
        .add_crew_tasks(&[(task("taaaaa", "oaaaaa", "working"), "Spec".into())])
        .unwrap();
    (dir, store)
}

fn allowed(command: &str, seconds: i64) -> CrewTaskAllowedRecord {
    CrewTaskAllowedRecord {
        task: "taaaaa".into(),
        command: command.into(),
        by: "user".into(),
        at: at(seconds),
    }
}

fn script(path: &str, sha: char, seconds: i64) -> CrewScriptRecord {
    CrewScriptRecord {
        goal: "oaaaaa".into(),
        path: path.into(),
        sha256: sha.to_string().repeat(64),
        bytes: 12,
        text: Some("echo checks\n".into()),
        asked_at: at(seconds),
        approved_at: None,
    }
}

fn rule(id: &str, state: &str, seconds: i64) -> CrewRuleRecord {
    CrewRuleRecord {
        id: id.into(),
        goal: "oaaaaa".into(),
        kind: "prefix".into(),
        value: "cargo test".into(),
        reason: Some("Tests only read.".into()),
        state: state.into(),
        proposed_at: at(seconds),
        decided_at: None,
        hits: 0,
        hit_at: None,
    }
}

/// SRPTGR5E: what was approved for the rest of a task outlives a restart, and ends with it.
#[test]
fn a_task_keeps_its_commands_approved_for_the_rest_of_it() {
    let (_dir, mut store) = with_task();
    store
        .allow_crew_task_command(&allowed("cargo test", 3))
        .unwrap();
    store
        .allow_crew_task_command(&allowed("ls /data", 4))
        .unwrap();
    let again = CrewTaskAllowedRecord {
        by: "lead".into(),
        ..allowed("cargo test", 5)
    };
    store.allow_crew_task_command(&again).unwrap();
    assert_eq!(
        store.crew_task_allowed().unwrap(),
        [allowed("ls /data", 4), again]
    );

    for index in 0..40 {
        store
            .allow_crew_task_command(&allowed(&format!("echo {index}"), 10 + index))
            .unwrap();
    }
    let kept = store.crew_task_allowed().unwrap();
    assert_eq!(kept.len(), KEPT_CREW_TASK_ALLOWED as usize);
    assert_eq!(kept[0].command, "echo 8");

    assert_eq!(store.forget_crew_task_allowed("taaaaa").unwrap(), 32);
    assert_eq!(store.crew_task_allowed().unwrap(), []);
}

/// SRPTGR5E.
#[test]
fn a_script_stays_approved_for_its_goal_while_it_is_the_same() {
    let (_dir, mut store) = with_task();
    let sha = "a".repeat(64);
    assert_eq!(
        store
            .crew_goal_script_allowed_by("oaaaaa", "bash check.sh", &sha)
            .unwrap(),
        None
    );
    store
        .allow_crew_goal_script("oaaaaa", "bash check.sh", &sha, "lead", at(3))
        .unwrap();
    assert_eq!(
        store
            .crew_goal_script_allowed_by("oaaaaa", "bash check.sh", &sha)
            .unwrap()
            .as_deref(),
        Some("lead")
    );
    let other = "b".repeat(64);
    assert_eq!(
        store
            .crew_goal_script_allowed_by("oaaaaa", "bash check.sh", &other)
            .unwrap(),
        None
    );
    assert_eq!(
        store
            .crew_goal_script_allowed_by("oaaaaa", "sh check.sh", &sha)
            .unwrap(),
        None
    );
    for index in 0..70 {
        store
            .allow_crew_goal_script(
                "oaaaaa",
                &format!("bash s{index}.sh"),
                &sha,
                "user",
                at(10 + index),
            )
            .unwrap();
    }
    assert_eq!(
        store
            .crew_goal_script_allowed_by("oaaaaa", "bash check.sh", &sha)
            .unwrap(),
        None
    );
    assert!(
        store
            .crew_goal_script_allowed_by("oaaaaa", "bash s69.sh", &sha)
            .unwrap()
            .is_some()
    );
}

/// SRPTGR5E: a changed script is compared with the version approved last.
#[test]
fn a_goal_keeps_its_scripts_as_they_were_asked() {
    let (_dir, mut store) = with_task();
    store.keep_crew_script(&script("check.sh", 'a', 3)).unwrap();
    assert_eq!(
        store
            .last_approved_crew_script("oaaaaa", "check.sh")
            .unwrap(),
        None
    );
    assert!(
        store
            .approve_crew_script("oaaaaa", "check.sh", &"a".repeat(64), at(4))
            .unwrap()
    );
    assert!(
        !store
            .approve_crew_script("oaaaaa", "check.sh", &"c".repeat(64), at(4))
            .unwrap()
    );
    store.keep_crew_script(&script("check.sh", 'b', 5)).unwrap();
    // Asked again, it keeps its approval and its text.
    let mut again = script("check.sh", 'a', 6);
    again.text = None;
    store.keep_crew_script(&again).unwrap();

    let approved = store
        .last_approved_crew_script("oaaaaa", "check.sh")
        .unwrap()
        .unwrap();
    assert_eq!(
        approved,
        CrewScriptRecord {
            asked_at: at(6),
            approved_at: Some(at(4)),
            ..script("check.sh", 'a', 3)
        }
    );
    assert_eq!(
        store
            .crew_script("oaaaaa", "check.sh", &"b".repeat(64))
            .unwrap(),
        Some(script("check.sh", 'b', 5))
    );
    assert_eq!(
        store
            .last_approved_crew_script("oaaaaa", "other.sh")
            .unwrap(),
        None
    );

    for index in 0..110 {
        store
            .keep_crew_script(&script(&format!("s{index}.sh"), 'd', 10 + index))
            .unwrap();
    }
    assert_eq!(
        store
            .crew_script("oaaaaa", "check.sh", &"b".repeat(64))
            .unwrap(),
        None
    );
    assert!(
        store
            .crew_script("oaaaaa", "s109.sh", &"d".repeat(64))
            .unwrap()
            .is_some()
    );
}

/// SRPTGR5E: only the person makes a rule active, and may end it.
#[test]
fn a_rule_goes_from_proposed_to_active_to_revoked() {
    let (_dir, mut store) = with_task();
    store.add_crew_rule(&rule("raaaaa", "proposed", 3)).unwrap();
    store.add_crew_rule(&rule("rbbbbb", "proposed", 4)).unwrap();
    assert_eq!(
        store.open_crew_rules().unwrap(),
        [rule("raaaaa", "proposed", 3), rule("rbbbbb", "proposed", 4)]
    );
    assert!(!store.count_crew_rule_hit("raaaaa", at(5)).unwrap());
    assert!(
        !store
            .decide_crew_rule("raaaaa", "active", "revoked", at(5))
            .unwrap()
    );
    assert!(
        store
            .decide_crew_rule("raaaaa", "proposed", "active", at(5))
            .unwrap()
    );
    assert!(
        store
            .decide_crew_rule("rbbbbb", "proposed", "declined", at(5))
            .unwrap()
    );
    assert!(store.count_crew_rule_hit("raaaaa", at(6)).unwrap());
    assert!(store.count_crew_rule_hit("raaaaa", at(7)).unwrap());
    let active = CrewRuleRecord {
        state: "active".into(),
        decided_at: Some(at(5)),
        hits: 2,
        hit_at: Some(at(7)),
        ..rule("raaaaa", "proposed", 3)
    };
    assert_eq!(
        store.open_crew_rules().unwrap(),
        std::slice::from_ref(&active)
    );
    assert!(
        store
            .decide_crew_rule("raaaaa", "active", "revoked", at(8))
            .unwrap()
    );
    assert!(!store.count_crew_rule_hit("raaaaa", at(9)).unwrap());
    assert_eq!(store.open_crew_rules().unwrap(), []);
    assert_eq!(
        store.crew_rule("raaaaa").unwrap(),
        Some(CrewRuleRecord {
            state: "revoked".into(),
            decided_at: Some(at(8)),
            ..active
        })
    );

    for index in 0..60 {
        let mut settled = rule(&format!("rc{index:04}"), "declined", 10 + index);
        settled.decided_at = Some(at(10 + index));
        store.add_crew_rule(&settled).unwrap();
    }
    assert_eq!(store.crew_rule("raaaaa").unwrap(), None);
    assert!(store.crew_rule("rc0059").unwrap().is_some());
}

/// SRPTGR5E: what a rule approved is kept with the goal's decisions.
#[test]
fn a_rules_hits_are_read_from_the_decisions() {
    let (_dir, mut store) = with_task();
    let decision = |id: &str, body: &str, seconds: i64| CrewAskRecord {
        id: id.into(),
        goal: "oaaaaa".into(),
        task: Some("taaaaa".into()),
        kind: "command".into(),
        body: body.into(),
        state: "answered".into(),
        answer: Some("approved".into()),
        answered_by: Some("user".into()),
        created_at: at(seconds),
        answered_at: Some(at(seconds)),
    };
    let first = decision("caaaaa", r#"{"command":"ls","rule":"raaaaa"}"#, 3);
    let second = decision("cbbbbb", r#"{"command":"ls -l","rule":"rbbbbb"}"#, 4);
    let third = decision("cccccc", r#"{"command":"ls -a","rule":"raaaaa"}"#, 5);
    store.add_crew_ask(&first).unwrap();
    store.add_crew_ask(&second).unwrap();
    store.add_crew_ask(&third).unwrap();
    store
        .add_crew_ask(&decision("cdddddd", r#"{"command":"ls"}"#, 6))
        .unwrap();
    store
        .add_crew_ask(&decision("ceeeeee", "not json", 7))
        .unwrap();
    store
        .add_crew_ask(&decision("cffffff", r#"{"rule":7}"#, 8))
        .unwrap();

    assert_eq!(
        store.crew_rule_hits("oaaaaa", None, 10).unwrap(),
        [third.clone(), second, first.clone()]
    );
    assert_eq!(
        store.crew_rule_hits("oaaaaa", Some("raaaaa"), 10).unwrap(),
        [third.clone(), first]
    );
    assert_eq!(
        store.crew_rule_hits("oaaaaa", Some("raaaaa"), 1).unwrap(),
        [third]
    );
    assert_eq!(store.crew_rule_hits("obbbbb", None, 10).unwrap(), []);
}
