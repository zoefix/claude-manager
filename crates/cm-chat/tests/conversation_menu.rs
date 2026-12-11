//! A menu of the CLI's own that the chat cannot show (`/mcp`, `/config`) holds the terminal's
//! keys: the plugin turns the fill away for a dialog, and when nothing else the conversation
//! knows of holds them, the status says a menu does until it closes. `closeMenu` closes it with
//! Esc and sends again what it turned away; anything else that holds the keys is refused.

mod support;

use cm_chat::conversation::{
    CommandOutcome, CommandRefused, Interest, Observation, ScreenFact, TerminalDialog,
};
use cm_chat_proto::{
    AttentionReason, CannotSend, ChatCommandResult, ChatNeed, ConversationState, PermissionModeId,
    TerminalOption, TerminalPrompt,
};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};
use support::typing::{entered, enters, filled, queue_texts, state};
use support::{Harness, event, permission, turn_start};

const ESC: &str = "\u{1b}";

/// Makes something hold the terminal's keys.
type Hold = fn(&mut Harness);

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

fn close(harness: &mut Harness, key: &str) -> CommandOutcome {
    harness.desktop_command(key, json!({ "kind": "closeMenu" }))
}

fn is_in_terminal(outcome: &CommandOutcome) -> bool {
    matches!(outcome, Err(CommandRefused::Busy(CannotSend::InTerminal)))
}

fn attention(reason: &str) -> Value {
    event(json!({ "kind": "attention", "reason": reason, "message": "", "skipped": false }))
}

fn confirmation() -> Observation {
    Observation::Dialog(Some(TerminalDialog {
        title: "Switch model?".to_owned(),
        options: Vec::new(),
    }))
}

/// Takes every message waiting back to the box.
fn unqueue(harness: &mut Harness) {
    let entries: Vec<String> = harness
        .viewer()
        .queue
        .iter()
        .map(|entry| entry.id.clone())
        .collect();
    for (index, entry) in entries.into_iter().enumerate() {
        let key = format!("u{index}");
        let taken = harness.command(&key, json!({ "kind": "unqueue", "entry": entry }));
        assert!(taken.is_ok(), "{taken:?}");
    }
    assert!(harness.viewer().queue.is_empty());
}

/// A message the box turned away for a dialog, with nothing else holding the keys.
fn turned_away() -> Harness {
    let mut harness = Harness::started();
    harness.send("k1", "check the login").ok();
    filled(&mut harness, Some("dialog"));
    harness
}

#[test]
fn a_fill_turned_away_while_nothing_known_holds_the_keys_says_a_menu_does() {
    let mut harness = turned_away();
    assert_eq!(need(&harness), menu());
    assert_eq!(state(&harness), ConversationState::NeedsAnswer);
    assert_eq!(
        queue_texts(&harness),
        [("check the login".to_owned(), true)]
    );
    let since = harness.conversation.menu_since();
    assert!(since.is_some());
    // Sending again tries it again: turned away again, the menu holds since the first time.
    harness.advance(1000);
    harness.send("k2", "and the logout").ok();
    filled(&mut harness, Some("dialog"));
    assert_eq!(harness.conversation.menu_since(), since);
    assert_eq!(need(&harness), menu());
    // Taken back, nothing waits behind it: what is sent now is refused, as for any terminal need.
    unqueue(&mut harness);
    let refused = harness.send("k3", "anything");
    assert!(is_in_terminal(&refused), "{refused:?}");
    assert_eq!(entered(&harness).len(), 2);
}

#[test]
fn a_fill_turned_away_by_what_the_conversation_knows_is_no_menu() {
    let holders: [(&str, Hold); 5] = [
        ("card", |held| held.line(permission("4"))),
        ("question", |held| held.line(attention("question"))),
        ("confirmation", |held| held.screen(confirmation())),
        ("fast switch", |held| {
            held.desktop_command("f1", json!({ "kind": "setFast", "isOn": true }))
                .ok();
        }),
        ("turn", |held| held.line(turn_start("t1"))),
    ];
    for (name, hold) in holders {
        let mut harness = Harness::started();
        harness.send("k1", "check the login").ok();
        hold(&mut harness);
        filled(&mut harness, Some("dialog"));
        let turned = [("check the login".to_owned(), true)];
        assert_eq!(queue_texts(&harness), turned, "{name}");
        assert_eq!(harness.conversation.menu_since(), None, "{name}");
        assert!(
            need(&harness).is_none_or(|need| need != menu().expect("a need")),
            "{name}"
        );
    }
    let mut switching = Harness::started();
    switching
        .command("m1", json!({ "kind": "setModel", "model": "opus" }))
        .ok();
    switching.send("k1", "check the login").ok();
    filled(&mut switching, Some("dialog"));
    assert_eq!(queue_texts(&switching).len(), 1);
    assert_eq!(switching.conversation.menu_since(), None, "model switch");
}

fn reads_menu(harness: &Harness) -> bool {
    let interest: Interest = harness.conversation.screen_interest();
    interest.contains(ScreenFact::Menu)
}

/// X8DD9AT2: what the menu shows goes with the need, for those away from the terminal.
#[test]
fn the_menu_read_off_the_screen_goes_with_the_need_until_it_closes() {
    let mut harness = Harness::started();
    assert!(!reads_menu(&harness));
    harness.send("k1", "check the login").ok();
    filled(&mut harness, Some("dialog"));
    assert!(reads_menu(&harness));
    let prompt = TerminalPrompt {
        title: "Select model".to_owned(),
        options: vec![TerminalOption {
            number: 1,
            text: "Default (recommended)".to_owned(),
            is_selected: true,
        }],
    };
    harness.screen(Observation::Menu(Some(prompt.clone())));
    let shown = Some(ChatNeed::Terminal {
        reason: AttentionReason::Menu,
        is_expired: false,
        prompt: Some(prompt),
    });
    assert_eq!(need(&harness), shown);
    // Turned away again, it is the same menu.
    harness.send("k2", "and the logout").ok();
    filled(&mut harness, Some("dialog"));
    assert_eq!(need(&harness), shown);
    harness.screen(Observation::Menu(None));
    assert_eq!(need(&harness), menu());
    harness.screen(Observation::Mode(Some(PermissionModeId::Default)));
    assert_eq!(need(&harness), None);
    assert!(!reads_menu(&harness));
}

#[test]
fn a_menu_is_gone_once_the_box_takes_a_fill_or_a_turn_starts() {
    let mut harness = turned_away();
    harness.send("k2", "again").ok();
    filled(&mut harness, None);
    assert_eq!(need(&harness), None);
    assert_eq!(harness.conversation.menu_since(), None);
    assert_eq!(enters(&harness), 1);

    let mut started = turned_away();
    started.line(turn_start("t1"));
    assert_eq!(started.conversation.menu_since(), None);
    assert_eq!(need(&started), None);
}

#[test]
fn the_footer_coming_back_closes_the_menu_and_sends_again_what_it_turned_away() {
    let mut harness = turned_away();
    harness.screen(Observation::Mode(None));
    assert_eq!(need(&harness), menu());
    assert_eq!(entered(&harness).len(), 1);
    harness.screen(Observation::Mode(Some(PermissionModeId::Default)));
    assert_eq!(need(&harness), None);
    assert_eq!(entered(&harness), ["check the login", "check the login"]);
    filled(&mut harness, None);
    assert_eq!(enters(&harness), 1);
    assert!(harness.viewer().queue.is_empty());
}

#[test]
fn the_footer_coming_back_sends_nothing_once_the_message_was_taken_back() {
    let mut harness = turned_away();
    unqueue(&mut harness);
    harness.screen(Observation::Mode(None));
    harness.screen(Observation::Mode(Some(PermissionModeId::Default)));
    assert_eq!(need(&harness), None);
    assert_eq!(entered(&harness).len(), 1);
}

#[test]
fn retry_is_refused_while_the_menu_holds_the_keys() {
    let mut harness = turned_away();
    let refused = harness.command("r1", json!({ "kind": "retry" }));
    assert!(is_in_terminal(&refused), "{refused:?}");
    assert_eq!(
        queue_texts(&harness),
        [("check the login".to_owned(), true)]
    );
    assert_eq!(entered(&harness).len(), 1);
}

#[test]
fn close_menu_types_esc_alone_and_sends_the_message_again_a_moment_later() {
    let mut harness = turned_away();
    assert_eq!(
        close(&mut harness, "c1").ok(),
        Some(ChatCommandResult::Done)
    );
    assert_eq!(harness.typed(), [ESC]);
    assert_eq!(need(&harness), None);
    assert_eq!(state(&harness), ConversationState::Idle);
    harness.advance(599);
    assert_eq!(entered(&harness).len(), 1, "not yet");
    harness.advance(1);
    assert_eq!(entered(&harness), ["check the login", "check the login"]);
    filled(&mut harness, None);
    assert_eq!(harness.typed(), [ESC, "\r"]);
    assert!(harness.viewer().queue.is_empty());
    // Its key answers once.
    assert_eq!(
        close(&mut harness, "c1").ok(),
        Some(ChatCommandResult::Done)
    );
    assert_eq!(harness.typed(), [ESC, "\r"]);
}

#[test]
fn close_menu_is_refused_while_a_card_a_question_a_confirmation_or_a_turn_holds_the_keys() {
    let holders: [(&str, Hold); 4] = [
        ("card", |held| {
            held.lines(vec![turn_start("t1"), permission("4")]);
        }),
        ("question", |held| held.line(attention("question"))),
        ("confirmation", |held| held.screen(confirmation())),
        ("turn", |held| held.line(turn_start("t1"))),
    ];
    for (name, hold) in holders {
        let mut harness = Harness::started();
        hold(&mut harness);
        let refused = close(&mut harness, "c1");
        assert!(is_in_terminal(&refused), "{name}: {refused:?}");
        assert!(harness.typed().is_empty(), "{name}");
    }
    // Known as a menu, then a question came: Esc would answer it.
    let mut asked = turned_away();
    asked.line(attention("question"));
    assert!(is_in_terminal(&close(&mut asked, "c1")));
    assert!(asked.typed().is_empty());
}

#[test]
fn close_menu_is_refused_when_no_menu_is_known() {
    let mut harness = Harness::started();
    let refused = close(&mut harness, "c1");
    assert!(
        matches!(refused, Err(CommandRefused::NoMenu)),
        "{refused:?}"
    );
    assert!(harness.typed().is_empty());
}

#[test]
fn a_menu_closed_with_esc_resends_nothing_once_a_turn_runs() {
    let mut harness = turned_away();
    close(&mut harness, "c1").ok();
    harness.line(turn_start("t1"));
    harness.advance(600);
    assert_eq!(entered(&harness).len(), 1);
    assert_eq!(
        queue_texts(&harness),
        [("check the login".to_owned(), true)]
    );
}
