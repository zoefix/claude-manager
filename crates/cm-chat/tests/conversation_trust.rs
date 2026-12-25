//! In a folder it was never in, the CLI asks in its terminal whether to trust it, before its plugin
//! runs: for as long as it does, the conversation needs the person there.

mod support;

use cm_chat::conversation::{Fact, Observation};
use cm_chat_proto::{AttentionReason, ChatNeed, ConversationState, TerminalOption, TerminalPrompt};
use pretty_assertions::assert_eq;
use support::typing::state;
use support::{Harness, hello, ready};

fn asked() -> TerminalPrompt {
    TerminalPrompt {
        title: "Is this a project you created or one you trust?".to_owned(),
        options: vec![TerminalOption {
            number: 1,
            text: "Yes, I trust this folder".to_owned(),
            is_selected: true,
        }],
    }
}

fn need(harness: &Harness) -> Option<ChatNeed> {
    harness.viewer().status.and_then(|status| status.need)
}

#[test]
fn it_needs_the_person_for_as_long_as_the_question_shows() {
    let mut harness = Harness::new();
    harness.line(ready());
    harness.send("k1", "check the login").ok();
    assert_eq!(need(&harness), None);
    harness.screen(Observation::Trust(Some(asked())));
    assert_eq!(state(&harness), ConversationState::NeedsAnswer);
    assert_eq!(
        need(&harness),
        Some(ChatNeed::Terminal {
            reason: AttentionReason::Dialog,
            is_expired: false,
            prompt: Some(asked()),
        })
    );
    assert_eq!(harness.conversation.trust_asked(), Some(&asked()));

    harness.screen(Observation::Trust(None));
    assert_eq!(need(&harness), None);
    assert_ne!(state(&harness), ConversationState::NeedsAnswer);
}

/// Its plugin runs only once the question was answered: what a late look still saw is old.
#[test]
fn its_plugin_up_is_the_end_of_the_question() {
    let mut harness = Harness::new();
    harness.line(ready());
    harness.screen(Observation::Trust(Some(asked())));
    harness.line(hello());
    assert_eq!(need(&harness), None);
    harness.screen(Observation::Trust(Some(asked())));
    assert_eq!(need(&harness), None);
    assert_eq!(harness.conversation.trust_asked(), None);
}

#[test]
fn one_that_ended_at_the_question_needs_nobody() {
    let mut harness = Harness::new();
    harness.line(ready());
    harness.screen(Observation::Trust(Some(asked())));
    harness.fact(Fact::ProgramExited { is_failure: false });
    assert_eq!(need(&harness), None);
    assert_ne!(state(&harness), ConversationState::NeedsAnswer);
}
