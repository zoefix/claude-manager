//! What only the desktop shows, kept as the session says it: the organization's hold on the
//! plugin, Ultracode's replies, fast mode and the styles, usage and the plan (`chatModel.test.ts`
//! and `chatModel.turns.test.ts` of the desktop).

mod support;

use cm_chat::conversation::{OrgStatus, SessionModes};
use cm_chat::wire::{MarketplaceState, PlanStatus, PluginTier, WorktreeBase};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};
use support::{Harness, event, permission, turn_start};

fn ready(plugin_dir: Option<&str>, marketplace: Option<&str>) -> Value {
    json!({ "type": "ready", "pluginDir": plugin_dir, "rendezvous": "/r.json", "cli": "2.1.325", "marketplace": marketplace })
}

fn hello(plugin: Option<&str>, tier: Option<&str>, managed: Option<bool>) -> Value {
    json!({ "type": "hello", "protocol": 2, "cli": "2.1.325", "model": null, "effort": null, "session": null,
        "plugin": plugin, "tier": tier, "managed": managed, "baseRef": null })
}

fn org(harness: &Harness) -> OrgStatus {
    harness.conversation.desktop().org.clone()
}

#[test]
fn takes_from_ready_what_became_of_the_managed_directory_and_whether_claude_gets_the_plugin() {
    let mut installed = Harness::new();
    installed.line(ready(Some("/p"), Some("installed")));
    assert_eq!(
        org(&installed),
        OrgStatus {
            marketplace: Some(MarketplaceState::Installed),
            ..OrgStatus::default()
        }
    );
    let mut seated = Harness::new();
    seated.line(ready(None, Some("current")));
    assert_eq!(
        org(&seated),
        OrgStatus {
            marketplace: Some(MarketplaceState::Current),
            uses_plugin_dir: false,
            ..OrgStatus::default()
        }
    );
    let mut plain = Harness::new();
    plain.line(ready(Some("/p"), None));
    assert_eq!(org(&plain), OrgStatus::default());
}

#[test]
fn takes_from_hello_the_plugins_version_its_tier_and_whether_the_session_is_managed() {
    let mut harness = Harness::new();
    harness.lines(vec![
        ready(None, Some("repaired")),
        hello(Some("0.1.3"), Some("prepend"), Some(true)),
    ]);
    assert_eq!(
        org(&harness),
        OrgStatus {
            marketplace: Some(MarketplaceState::Repaired),
            uses_plugin_dir: false,
            plugin_version: Some("0.1.3".to_owned()),
            tier: Some(PluginTier::Prepend),
            is_managed: Some(true),
            has_skipped_prompt: false,
        }
    );
}

#[test]
fn takes_a_plugin_that_cannot_tell_at_its_word_and_a_later_hello_over_an_earlier_one() {
    let mut harness = Harness::new();
    harness.lines(vec![ready(Some("/p"), None), hello(None, None, None)]);
    assert_eq!(org(&harness), OrgStatus::default());
    harness.line(hello(Some("0.1.4"), Some("append"), Some(false)));
    assert_eq!(
        (org(&harness).tier, org(&harness).is_managed),
        (Some(PluginTier::Append), Some(false))
    );
    harness.line(hello(None, None, None));
    assert_eq!(org(&harness), OrgStatus::default());
}

#[test]
fn leaves_the_conversation_as_it_was_and_asks_what_the_session_offers() {
    let mut harness = Harness::new();
    harness.lines(vec![permission("1"), turn_start("t")]);
    let items = harness.items();
    harness.lines(vec![ready(Some("/p"), Some("current")), support::hello()]);
    assert_eq!(harness.items(), items);
    let asked: Vec<Value> = ["usage", "list_commands", "list_models", "read_modes"]
        .iter()
        .flat_map(|kind| harness.sent(kind))
        .collect();
    assert_eq!(asked.len(), 4);
}

#[test]
fn ends_a_conversation_the_chat_cannot_follow() {
    for line in [
        json!({ "type": "ready", "pluginDir": "/p", "rendezvous": "/r.json", "cli": "2.0.1" }),
        json!({ "type": "hello", "protocol": 3, "cli": "2.1.325" }),
    ] {
        let mut harness = Harness::new();
        if line["type"] == "hello" {
            harness.line(support::ready());
        }
        harness.line(line);
        assert!(harness.conversation.is_ended());
        assert!(matches!(
            harness.viewer().end,
            Some(cm_chat_proto::ChatEventBody::Ended {
                reason: cm_chat_proto::ChatEndReason::Unsupported
            })
        ));
        assert!(
            harness
                .requests
                .iter()
                .any(|request| matches!(request, cm_chat::conversation::Request::CloseBridge))
        );
    }
}

#[test]
fn takes_the_base_the_sessions_settings_name_from_hello() {
    let mut harness = Harness::new();
    let mut head = support::hello();
    head["baseRef"] = json!("head");
    harness.line(head);
    assert_eq!(
        harness.conversation.desktop().base_ref,
        Some(WorktreeBase::Head)
    );
    harness.line(support::hello());
    assert_eq!(harness.conversation.desktop().base_ref, None);
}

#[test]
fn keeps_usage_and_the_plan_as_the_session_reports_them_and_the_plan_with_its_turn() {
    let mut harness = Harness::started();
    let unfinished = || {
        event(json!({ "kind": "plan", "items": [{ "content": "Do it", "status": "in_progress" }] }))
    };
    harness.lines(vec![
        turn_start("t"),
        unfinished(),
        event(json!({ "kind": "usage", "context": { "tokens": 10, "window": 100, "percent": 10 }, "rateLimits": [], "cost": { "usd": 0.5 } })),
    ]);
    let desktop = harness.conversation.desktop();
    assert_eq!(desktop.plan[0].status, PlanStatus::InProgress);
    assert_eq!(
        desktop.usage.as_ref().and_then(|usage| usage.cost_usd),
        Some(0.5)
    );
    assert!(harness.items().is_empty());
    // Steps left or not, the next turn starts without it, until it writes one: the same again too.
    harness.line(turn_start("u"));
    assert!(harness.conversation.desktop().plan.is_empty());
    harness.line(unfinished());
    assert_eq!(harness.conversation.desktop().plan.len(), 1);
    harness.line(event(
        json!({ "kind": "plan", "items": [{ "content": "Do it", "status": "completed" }] }),
    ));
    harness.line(turn_start("v"));
    assert!(harness.conversation.desktop().plan.is_empty());
}

#[test]
fn notes_each_ultracode_reply_without_taking_it_for_the_outcome() {
    let mut harness = Harness::started();
    harness.line(event(
        json!({ "kind": "ultracode", "isOn": true, "text": "" }),
    ));
    let reply = harness
        .conversation
        .desktop()
        .ultracode_reply
        .clone()
        .expect("a reply");
    assert_eq!(
        (reply.serial, reply.is_on, reply.is_awaited),
        (1, Some(true), false)
    );
    harness.line(event(
        json!({ "kind": "ultracode", "isOn": true, "text": "said" }),
    ));
    let desktop = harness.conversation.desktop();
    assert_eq!(
        desktop
            .ultracode_reply
            .as_ref()
            .map(|reply| (reply.serial, reply.text.as_str())),
        Some((2, "said"))
    );
    assert!(!desktop.is_ultracode);
    assert!(harness.items().is_empty());
}

#[test]
fn shows_an_effort_report_the_person_typed_and_notes_it_for_the_screen_to_confirm() {
    for (args, is_on) in [
        ("ultracode on", Some(true)),
        ("ultracode off", Some(false)),
        ("ULTRACODE  ON ", Some(true)),
        ("ultracode", None),
        ("", None),
    ] {
        let mut harness = Harness::started();
        harness.line(event(
            json!({ "kind": "command_output", "name": "effort", "args": args, "text": "" }),
        ));
        assert_eq!(harness.kinds(), ["command"], "{args}");
        let reply = harness
            .conversation
            .desktop()
            .ultracode_reply
            .clone()
            .expect("a reply");
        assert_eq!((reply.is_on, reply.is_awaited), (is_on, false), "{args}");
    }
    for args in ["high", "ultracodes"] {
        let mut harness = Harness::started();
        harness.line(event(
            json!({ "kind": "command_output", "name": "effort", "args": args, "text": "" }),
        ));
        assert_eq!(harness.kinds(), ["command"]);
        assert!(
            harness.conversation.desktop().ultracode_reply.is_none(),
            "{args}"
        );
    }
}

#[test]
fn leaves_ultracode_to_the_clis_words_when_another_command_runs() {
    let mut harness = Harness::started();
    harness.line(event(
        json!({ "kind": "command_output", "name": "status", "args": "", "text": "ok" }),
    ));
    assert_eq!(harness.kinds(), ["command"]);
    assert!(harness.conversation.desktop().ultracode_reply.is_none());
}

fn modes(fast: bool, style: Option<&str>, styles: &[&str], is_locked: bool) -> Value {
    event(
        json!({ "kind": "modes", "fast": fast, "outputStyle": style, "outputStyles": styles,
        "isStyleListComplete": true, "isStyleLocked": is_locked }),
    )
}

#[test]
fn takes_the_styles_from_every_reading_and_fast_mode_only_while_it_is_unknown() {
    let mut harness = Harness::started();
    assert_eq!(
        harness.conversation.desktop().modes,
        SessionModes::default()
    );
    harness.line(modes(true, None, &["default", "Concise"], true));
    let read = harness.conversation.desktop().modes.clone();
    assert_eq!(
        (
            read.is_fast,
            read.output_styles.len(),
            read.is_style_list_complete,
            read.is_style_locked
        ),
        (Some(true), 2, true, true)
    );
    harness.line(modes(
        false,
        Some("Concise"),
        &["default", "Concise"],
        false,
    ));
    let again = harness.conversation.desktop().modes.clone();
    assert_eq!(
        (
            again.is_fast,
            again.output_style.as_deref(),
            again.is_style_locked
        ),
        (Some(true), Some("Concise"), false)
    );
    let mut empty = Harness::started();
    empty.line(modes(false, None, &[], false));
    let modes = empty.conversation.desktop().modes.clone();
    assert_eq!(
        (modes.output_styles, modes.is_style_list_complete),
        (SessionModes::default().output_styles, false)
    );
}

#[test]
fn follows_a_fast_typed_in_the_terminal_by_its_words_else_by_the_setting() {
    for (text, setting, expected) in [
        ("Fast mode ON", Some(false), Some(true)),
        ("", Some(false), Some(false)),
        ("Fast mode requires usage credits", None, None),
    ] {
        let mut harness = Harness::started();
        harness.line(event(json!({ "kind": "fast", "requestId": null, "isOn": null, "text": text, "setting": setting })));
        assert_eq!(
            harness.conversation.desktop().modes.is_fast,
            expected,
            "{text}"
        );
    }
}

#[test]
fn leaves_answers_to_requests_it_did_not_make_without_a_trace() {
    let mut harness = Harness::started();
    let before = harness.events.len();
    harness.lines(vec![
        event(json!({ "kind": "output_style", "requestId": "m-2", "name": "Concise", "current": "Concise", "text": "" })),
        event(json!({ "kind": "prompt_filled", "requestId": "p-1", "isFilled": true, "refusal": null })),
    ]);
    assert_eq!(harness.events.len(), before);
    assert!(harness.requests.is_empty());
}
