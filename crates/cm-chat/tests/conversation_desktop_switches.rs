//! The desktop's commands the engine carries out: Ultracode, fast mode, the output style and
//! stopping a background task (`ultracodeControl.test.ts`, `sessionModes.test.ts` and
//! `tasks/taskStop.test.ts` of the desktop), each answered at once and confirmed by the CLI.

mod support;

use cm_chat::conversation::{
    CommandRefused, DesktopSwitch, Observation, ScreenFact, SwitchResult, TaskState,
    UltracodeOutcome,
};
use cm_chat_proto::{AttentionReason, Capability, ChatCommandResult, ChatNeed};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};
use support::{Harness, event, tool_end, tool_start, turn_end, turn_start};

fn last_outcome(harness: &Harness) -> Option<(String, DesktopSwitch, SwitchResult)> {
    harness
        .conversation
        .desktop()
        .outcomes
        .last()
        .map(|outcome| (outcome.key.clone(), outcome.switch, outcome.result.clone()))
}

fn done(key: &str, switch: DesktopSwitch) -> Option<(String, DesktopSwitch, SwitchResult)> {
    Some((key.to_owned(), switch, SwitchResult::Done))
}

fn failed(
    key: &str,
    switch: DesktopSwitch,
    reason: Option<&str>,
) -> Option<(String, DesktopSwitch, SwitchResult)> {
    let reason = reason.map(str::to_owned);
    Some((key.to_owned(), switch, SwitchResult::Failed { reason }))
}

fn unconfirmed(key: &str, switch: DesktopSwitch) -> Option<(String, DesktopSwitch, SwitchResult)> {
    Some((key.to_owned(), switch, SwitchResult::Unconfirmed))
}

fn ultracode(
    harness: &mut Harness,
    key: &str,
    is_on: bool,
) -> cm_chat::conversation::CommandOutcome {
    harness.desktop_command(key, json!({ "kind": "setUltracode", "isOn": is_on }))
}

fn reply(is_on: bool, text: &str) -> Value {
    event(json!({ "kind": "ultracode", "isOn": is_on, "text": text }))
}

#[test]
fn switches_ultracode_once_the_clis_words_say_so() {
    let mut harness = Harness::started();
    assert_eq!(
        ultracode(&mut harness, "u1", true).ok(),
        Some(ChatCommandResult::Done)
    );
    assert_eq!(
        harness.sent("set_ultracode"),
        [json!({ "type": "set_ultracode", "isOn": true })]
    );
    let shown = harness.conversation.chat_desktop().ultracode;
    assert_eq!(
        (shown.is_switching, shown.unanswered, shown.is_on),
        (true, 1, false)
    );
    assert!(
        harness
            .conversation
            .screen_interest()
            .contains(ScreenFact::Ultracode)
    );
    harness.line(reply(true, ""));
    assert!(harness.conversation.desktop().is_switching_ultracode);
    harness.screen(Observation::Ultracode(UltracodeOutcome::On));
    let desktop = harness.conversation.desktop();
    assert!(desktop.is_ultracode && !desktop.is_switching_ultracode);
    assert_eq!(last_outcome(&harness), done("u1", DesktopSwitch::Ultracode));
    let again = ultracode(&mut harness, "u1", false);
    assert_eq!(again.ok(), Some(ChatCommandResult::Done));
    assert_eq!(
        harness.sent("set_ultracode").len(),
        1,
        "the same key does nothing twice"
    );
}

#[test]
fn takes_the_outcome_from_the_reply_or_a_refusal_from_the_screen() {
    let mut said = Harness::started();
    ultracode(&mut said, "u1", true).ok();
    said.line(reply(true, "Ultracode on (this session only)"));
    assert_eq!(last_outcome(&said), done("u1", DesktopSwitch::Ultracode));
    assert!(said.conversation.desktop().is_ultracode);
    let mut refused = Harness::started();
    ultracode(&mut refused, "u2", true).ok();
    refused.screen(Observation::Ultracode(UltracodeOutcome::Off));
    assert!(
        refused.conversation.desktop().is_switching_ultracode,
        "not its answer"
    );
    refused.screen(Observation::Ultracode(UltracodeOutcome::Refused(
        "Ultracode needs a Max plan.".to_owned(),
    )));
    assert_eq!(
        last_outcome(&refused),
        failed(
            "u2",
            DesktopSwitch::Ultracode,
            Some("Ultracode needs a Max plan.")
        )
    );
    assert!(!refused.conversation.desktop().is_ultracode);
}

#[test]
fn waits_for_an_idle_cli_and_then_says_it_was_not_confirmed() {
    let mut harness = Harness::started();
    harness.line(turn_start("t"));
    ultracode(&mut harness, "u1", true).ok();
    harness.advance(130_000);
    assert!(harness.conversation.desktop().is_switching_ultracode);
    harness.line(turn_end("t", "answer"));
    harness.advance(119_000);
    assert!(harness.conversation.desktop().is_switching_ultracode);
    harness.advance(1_000);
    assert_eq!(
        last_outcome(&harness),
        unconfirmed("u1", DesktopSwitch::Ultracode)
    );
    let mut answered = Harness::started();
    ultracode(&mut answered, "u2", false).ok();
    answered.line(reply(false, ""));
    answered.advance(3_000);
    assert_eq!(
        last_outcome(&answered),
        failed("u2", DesktopSwitch::Ultracode, None)
    );
}

#[test]
fn refuses_a_second_switch_and_one_before_the_session_is_ready() {
    let mut harness = Harness::started();
    ultracode(&mut harness, "u1", true).ok();
    let second = ultracode(&mut harness, "u2", false);
    assert!(
        matches!(second, Err(CommandRefused::Switching)),
        "{second:?}"
    );
    let mut early = Harness::new();
    let refused = ultracode(&mut early, "u1", true);
    assert!(
        matches!(refused, Err(CommandRefused::NotReady)),
        "{refused:?}"
    );
    assert!(early.requests.is_empty());
    let mut plain = Harness::started();
    let unsupported = plain.desktop_command_with(
        Capability::V1.to_vec(),
        "u1",
        json!({ "kind": "setUltracode", "isOn": true }),
    );
    assert!(
        matches!(unsupported, Err(CommandRefused::Invalid(_))),
        "{unsupported:?}"
    );
    let theirs = plain.desktop_command("r1", json!({ "kind": "refresh", "what": "usage" }));
    assert!(
        matches!(theirs, Err(CommandRefused::NotOffered)),
        "{theirs:?}"
    );
    assert!(plain.requests.is_empty());
}

#[test]
fn takes_up_what_the_cli_did_with_no_switch_waiting_from_the_screen() {
    let typed = || {
        event(
            json!({ "kind": "command_output", "name": "effort", "args": "ultracode on", "text": "" }),
        )
    };
    let mut after = Harness::started();
    after.line(typed());
    assert!(!after.conversation.desktop().is_ultracode);
    after.screen(Observation::Ultracode(UltracodeOutcome::On));
    assert!(after.conversation.desktop().is_ultracode);
    let mut before = Harness::started();
    before.screen(Observation::Ultracode(UltracodeOutcome::On));
    assert!(!before.conversation.desktop().is_ultracode, "no reply yet");
    before.line(typed());
    assert!(before.conversation.desktop().is_ultracode);
    let mut late = Harness::started();
    late.line(typed());
    late.advance(3_000);
    late.screen(Observation::Ultracode(UltracodeOutcome::On));
    assert!(!late.conversation.desktop().is_ultracode, "past the moment");
}

fn fast(harness: &mut Harness, key: &str, is_on: bool) -> cm_chat::conversation::CommandOutcome {
    harness.desktop_command(key, json!({ "kind": "setFast", "isOn": is_on }))
}

fn fast_answer(harness: &mut Harness, text: &str, setting: Option<bool>) {
    let request_id = harness.sent("set_fast").last().expect("a switch")["requestId"].clone();
    harness.line(event(json!({ "kind": "fast", "requestId": request_id, "isOn": null, "text": text, "setting": setting })));
}

#[test]
fn switches_fast_mode_by_the_plugins_answer() {
    for (text, setting, result, is_fast) in [
        ("Fast mode ON", None, SwitchResult::Done, Some(true)),
        (
            "Fast mode OFF",
            Some(true),
            SwitchResult::Failed { reason: None },
            Some(false),
        ),
        (
            "Fast mode requires usage credits. Add some.",
            None,
            SwitchResult::Failed {
                reason: Some("Fast mode requires usage credits.".to_owned()),
            },
            None,
        ),
        ("", Some(true), SwitchResult::Done, Some(true)),
    ] {
        let mut harness = Harness::started();
        assert_eq!(
            fast(&mut harness, "f1", true).ok(),
            Some(ChatCommandResult::Done)
        );
        assert!(harness.conversation.chat_desktop().modes.is_switching_fast);
        fast_answer(&mut harness, text, setting);
        let modes = harness.conversation.chat_desktop().modes;
        assert_eq!(
            (modes.is_fast, modes.is_switching_fast),
            (is_fast, false),
            "{text}"
        );
        assert_eq!(
            last_outcome(&harness),
            Some(("f1".to_owned(), DesktopSwitch::Fast, result)),
            "{text}"
        );
    }
}

#[test]
fn looks_at_the_screen_when_the_plugin_says_nothing_of_fast_mode() {
    let mut drawn = Harness::started();
    fast(&mut drawn, "f1", true).ok();
    drawn.screen(Observation::Fast(true));
    assert!(drawn.conversation.desktop().modes.is_switching_fast);
    fast_answer(&mut drawn, "", None);
    assert_eq!(last_outcome(&drawn), done("f1", DesktopSwitch::Fast));
    let mut later = Harness::started();
    fast(&mut later, "f2", false).ok();
    fast_answer(&mut later, "", None);
    later.advance(1_000);
    later.screen(Observation::Fast(false));
    assert_eq!(last_outcome(&later), done("f2", DesktopSwitch::Fast));
    let mut silent = Harness::started();
    fast(&mut silent, "f3", true).ok();
    silent.advance(120_000);
    assert!(
        silent
            .conversation
            .screen_interest()
            .contains(ScreenFact::Fast)
    );
    silent.advance(3_000);
    assert_eq!(
        last_outcome(&silent),
        unconfirmed("f3", DesktopSwitch::Fast)
    );
    assert!(
        !silent
            .conversation
            .screen_interest()
            .contains(ScreenFact::Fast)
    );
}

#[test]
fn leaves_a_dialog_fast_mode_opens_to_the_person() {
    let dialog = cm_chat::conversation::TerminalDialog {
        title: "Switch model?".to_owned(),
        options: Vec::new(),
    };
    let mut harness = Harness::started();
    fast(&mut harness, "f1", true).ok();
    assert!(
        harness
            .conversation
            .screen_interest()
            .contains(ScreenFact::Dialog)
    );
    harness.screen(Observation::Dialog(None));
    harness.screen(Observation::Dialog(Some(dialog)));
    assert!(harness.typed().is_empty());
    assert_eq!(
        harness.viewer().status.and_then(|status| status.need),
        Some(ChatNeed::Terminal {
            reason: AttentionReason::Dialog,
            is_expired: false,
            prompt: None,
        })
    );
}

fn style(harness: &mut Harness, key: &str, name: &str) {
    harness
        .desktop_command(key, json!({ "kind": "setOutputStyle", "name": name }))
        .ok();
}

fn style_answer(harness: &mut Harness, current: Option<&str>, text: &str) {
    let request_id =
        harness.sent("set_output_style").last().expect("a switch")["requestId"].clone();
    harness.line(event(json!({ "kind": "output_style", "requestId": request_id, "name": "x", "current": current, "text": text })));
}

#[test]
fn switches_the_output_style_as_the_cli_confirms_it() {
    let mut harness = Harness::started();
    style(&mut harness, "s1", "Concise");
    assert_eq!(harness.sent("set_output_style")[0]["name"], "Concise");
    assert!(harness.conversation.desktop().modes.is_switching_style);
    style_answer(&mut harness, Some("concise"), "");
    let modes = harness.conversation.desktop().modes.clone();
    assert_eq!(
        (modes.output_style.as_deref(), modes.is_switching_style),
        (Some("concise"), false)
    );
    assert_eq!(
        last_outcome(&harness),
        done("s1", DesktopSwitch::OutputStyle)
    );
    style(&mut harness, "s2", "default");
    style_answer(&mut harness, None, "");
    assert_eq!(harness.conversation.desktop().modes.output_style, None);
    style(&mut harness, "s3", "Learning");
    style_answer(&mut harness, Some("Concise"), "No such style. Try another.");
    assert_eq!(
        last_outcome(&harness),
        failed("s3", DesktopSwitch::OutputStyle, Some("No such style."))
    );
    style(&mut harness, "s4", "Learning");
    harness.advance(120_000);
    assert_eq!(
        last_outcome(&harness),
        unconfirmed("s4", DesktopSwitch::OutputStyle)
    );
}

fn background(harness: &mut Harness) {
    harness.lines(vec![
        tool_start(
            "b",
            "Bash",
            json!({ "command": "npm run build", "run_in_background": true }),
        ),
        tool_end("b", json!({ "task": { "id": "bash_7", "name": "build" } })),
    ]);
}

fn stop(harness: &mut Harness, key: &str, task: &str) -> cm_chat::conversation::CommandOutcome {
    harness.desktop_command(key, json!({ "kind": "stopTask", "task": task }))
}

#[test]
fn stops_a_background_task_once_and_says_what_the_cli_answered() {
    let mut harness = Harness::started();
    background(&mut harness);
    assert_eq!(
        stop(&mut harness, "x1", "b").ok(),
        Some(ChatCommandResult::Done)
    );
    assert_eq!(
        stop(&mut harness, "x2", "b").ok(),
        Some(ChatCommandResult::Done)
    );
    let sent = harness.sent("stop_task");
    assert_eq!((sent.len(), sent[0]["task"].as_str()), (1, Some("bash_7")));
    assert_eq!(harness.conversation.stopping_tasks(), ["b"]);
    let request_id = sent[0]["requestId"].clone();
    harness.line(event(json!({ "kind": "task_stop", "requestId": request_id, "task": "bash_7", "ok": true, "text": "" })));
    assert_eq!(harness.conversation.tasks()[0].state, TaskState::Stopped);
    assert_eq!(last_outcome(&harness), done("x1", DesktopSwitch::StopTask));
    assert!(harness.conversation.stopping_tasks().is_empty());
    let gone = stop(&mut harness, "x3", "b");
    assert!(matches!(gone, Err(CommandRefused::NoTask)), "{gone:?}");
    let unknown = stop(&mut harness, "x4", "nothing");
    assert!(
        matches!(unknown, Err(CommandRefused::NoTask)),
        "{unknown:?}"
    );
}

#[test]
fn says_why_the_cli_would_not_stop_a_task_or_that_it_said_nothing() {
    let mut refused = Harness::started();
    background(&mut refused);
    stop(&mut refused, "x1", "b").ok();
    let request_id = refused.sent("stop_task")[0]["requestId"].clone();
    let long = format!("  {}", "no ".repeat(200));
    refused.line(event(json!({ "kind": "task_stop", "requestId": request_id, "task": "bash_7", "ok": false, "text": long })));
    let Some((
        _,
        _,
        SwitchResult::Failed {
            reason: Some(reason),
        },
    )) = last_outcome(&refused)
    else {
        panic!("not a refusal: {:?}", last_outcome(&refused));
    };
    assert!(
        reason.starts_with("no no") && reason.chars().count() <= 300,
        "{reason}"
    );
    assert_eq!(refused.conversation.tasks()[0].state, TaskState::Running);
    let mut silent = Harness::started();
    background(&mut silent);
    stop(&mut silent, "x1", "b").ok();
    silent.advance(10_000);
    assert_eq!(
        last_outcome(&silent),
        unconfirmed("x1", DesktopSwitch::StopTask)
    );
}

#[test]
fn ends_every_switch_on_its_way_when_the_conversation_ends() {
    let mut harness = Harness::started();
    background(&mut harness);
    ultracode(&mut harness, "u1", true).ok();
    fast(&mut harness, "f1", true).ok();
    style(&mut harness, "s1", "Concise");
    stop(&mut harness, "x1", "b").ok();
    harness.fact(cm_chat::conversation::Fact::ProgramExited { is_failure: false });
    let outcomes = &harness.conversation.desktop().outcomes;
    assert_eq!(outcomes.len(), 4);
    assert!(
        outcomes
            .iter()
            .all(|outcome| outcome.result == SwitchResult::Failed { reason: None })
    );
    let desktop = harness.conversation.chat_desktop();
    assert!(!desktop.ultracode.is_switching && !desktop.modes.is_switching_fast);
    let ended = ultracode(&mut harness, "u2", true);
    assert!(matches!(ended, Err(CommandRefused::Ended)), "{ended:?}");
}
