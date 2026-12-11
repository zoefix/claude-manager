//! A new session opens `/model` once to read the models' names, and closes what it opened whether
//! or not it could read it: Enter there would save a model as the account's default. The crew's
//! conversations never open it (X8DD9AT2).

mod support;

use cm_chat::conversation::Observation;
use cm_chat_proto::{AttentionReason, ChatNeed, PermissionModeId};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};
use support::typing::{entered, filled};
use support::{Harness, event, turn_start};

const MODEL: &str = "\u{1b}[200~/model\u{1b}[201~";
const ESC: &str = "\u{1b}";

/// What happens in the terminal meanwhile.
type Meanwhile = fn(&mut Harness);

/// A new session's conversation once its plugin said `hello`.
fn new_session(reads_models: bool) -> Harness {
    let mut config = support::config();
    config.is_resumed = false;
    config.reads_models = reads_models;
    let mut harness = Harness::with(config);
    harness.lines(vec![support::ready(), support::hello()]);
    harness
}

/// `/model` typed and entered; its dialog is never read.
fn opened() -> Harness {
    let mut harness = new_session(true);
    harness.advance(900);
    assert_eq!(harness.typed(), [MODEL, "\r"]);
    harness
}

fn closed_by_cli() -> Value {
    event(json!({ "kind": "command_output", "name": "model", "args": "", "text": "Kept model" }))
}

fn menu() -> Option<ChatNeed> {
    Some(ChatNeed::Terminal {
        reason: AttentionReason::Menu,
        is_expired: false,
        prompt: None,
    })
}

fn need(harness: &Harness) -> Option<ChatNeed> {
    harness.viewer().status.and_then(|status| status.need)
}

/// X8DD9AT2.
#[test]
fn a_conversation_that_reads_no_models_never_opens_the_menu_and_sends_at_once() {
    let mut harness = new_session(false);
    harness.advance(20_000);
    assert!(harness.typed().is_empty(), "{:?}", harness.typed());
    harness.send("k1", "hello").ok();
    assert_eq!(entered(&harness), ["hello"]);
}

/// X8DD9AT2: 2.1.341 drew a dialog that was not recognized, and nothing closed it.
#[test]
fn closes_the_menu_it_opened_also_when_it_could_not_read_it() {
    let mut harness = opened();
    harness.send("k1", "hello").ok();
    harness.advance(9_999);
    assert_eq!(harness.typed(), [MODEL, "\r"]);
    harness.advance(1);
    assert_eq!(harness.typed(), [MODEL, "\r", ESC]);
    assert!(harness.sent("fill_prompt").is_empty(), "the message waits");
    harness.line(closed_by_cli());
    assert!(
        harness.items().is_empty(),
        "closing it is no command of the person's"
    );
    assert_eq!(entered(&harness), ["hello"]);
    assert_eq!(need(&harness), None);
}

/// X8DD9AT2.
#[test]
fn a_menu_esc_left_open_is_told_at_once_and_ends_with_the_footer() {
    let mut harness = opened();
    harness.screen(Observation::Mode(None));
    harness.send("k1", "hello").ok();
    harness.advance(10_000);
    assert_eq!(harness.typed().last().map(String::as_str), Some(ESC));
    assert_eq!(need(&harness), None, "the CLI has a moment to close it");
    harness.advance(5_000);
    assert_eq!(
        need(&harness),
        menu(),
        "before the box turns the message away"
    );
    let since = harness.conversation.menu_since();
    assert!(since.is_some());
    filled(&mut harness, Some("dialog"));
    assert_eq!(harness.conversation.menu_since(), since);
    harness.screen(Observation::Mode(Some(PermissionModeId::Default)));
    assert_eq!(need(&harness), None);
    assert_eq!(entered(&harness), ["hello", "hello"]);
}

#[test]
fn no_menu_is_told_once_the_footer_came_back_or_a_turn_runs_after_esc() {
    let after_esc: [(&str, Meanwhile); 2] = [
        ("footer", |harness| {
            harness.screen(Observation::Mode(Some(PermissionModeId::Default)));
        }),
        ("turn", |harness| harness.line(turn_start("t1"))),
    ];
    for (name, after) in after_esc {
        let mut harness = opened();
        harness.screen(Observation::Mode(None));
        harness.advance(10_000);
        assert_eq!(harness.typed(), [MODEL, "\r", ESC], "{name}");
        after(&mut harness);
        harness.advance(5_000);
        assert_eq!(need(&harness), None, "{name}");
        assert_eq!(harness.conversation.menu_since(), None, "{name}");
    }
}

#[test]
fn presses_no_esc_on_a_dialog_it_could_not_read_once_a_turn_or_a_question_came() {
    let came: [(&str, Value); 2] = [
        ("turn", turn_start("t1")),
        (
            "question",
            event(
                json!({ "kind": "attention", "reason": "question", "message": "", "skipped": false }),
            ),
        ),
    ];
    for (name, line) in came {
        let mut harness = opened();
        harness.line(line);
        harness.advance(20_000);
        assert_eq!(harness.typed(), [MODEL, "\r"], "{name}");
        assert_eq!(harness.conversation.menu_since(), None, "{name}");
    }
}
