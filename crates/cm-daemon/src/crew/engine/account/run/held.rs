//! What holds a member's conversation in its terminal (a menu of Claude Code's own, what only the
//! person answers there): told to the crew as it starts, changes and ends, put to it as a
//! question, and a menu closed with Esc, which picks nothing, when someone answers so.

use std::sync::Arc;

use cm_proto::chat::{AttentionReason, ChatNeed, TerminalPrompt};
use cm_proto::{CrewQuestionKind, ErrorCode};
use jiff::Timestamp;

use super::super::super::{CLOSE_MENU, MenuClosing, Output, TerminalHold};
use super::{Run, key};
use crate::team::watchdog::Quiet;

/// In place of a card, for what Claude Code asks in its terminal.
pub(super) const IN_TERMINAL: &str = "terminal";

impl Run<'_> {
    /// Claude Code waits in its terminal for what the conversation cannot show.
    pub(super) async fn terminal_need(&mut self, need: Option<&ChatNeed>) {
        let shown = match need {
            Some(ChatNeed::Terminal { reason, prompt, .. }) => Some((*reason, prompt.clone())),
            _ => None,
        };
        let was = self.waits_for.as_deref() == Some(IN_TERMINAL);
        match shown {
            Some((reason, prompt)) if was || self.waits_for.is_none() => {
                // A turn's end forgets what it waited for, not since when the terminal holds it.
                let since = self
                    .hold
                    .as_ref()
                    .map_or_else(Timestamp::now, |hold| hold.since);
                let hold = TerminalHold {
                    since,
                    reason,
                    prompt,
                };
                let is_news = !was || self.hold.as_ref() != Some(&hold);
                self.waits_for = Some(IN_TERMINAL.to_owned());
                self.hold = Some(hold);
                if is_news {
                    self.tell_hold().await;
                }
            }
            Some(_) => {}
            None => {
                let had = self.hold.take().is_some();
                if was {
                    self.waits_for = None;
                    self.quiet = Quiet::new();
                }
                if was || had {
                    self.say(Output::Held(None)).await;
                }
                if was
                    && self.is_turn_on
                    && let Some((kind, text)) = self.turns.steps.turn_began()
                {
                    self.say(Output::Activity { kind, text }).await;
                }
            }
        }
    }

    /// The crew hears what holds the terminal now, and has it as a question: a message that
    /// came meanwhile waits for it to free up.
    pub(super) async fn tell_hold(&mut self) {
        let Some(hold) = self.hold.clone() else {
            return;
        };
        let (text, options) = question(&hold);
        self.say(Output::Held(Some(hold))).await;
        self.say(Output::Needs {
            kind: CrewQuestionKind::Terminal,
            text,
            options,
        })
        .await;
    }

    /// Esc closes a menu of Claude Code's own that holds the terminal, and nothing else: there it
    /// would deny or cancel what waits for the person.
    pub(super) async fn close_menu(&mut self) -> MenuClosing {
        match &self.hold {
            None => return MenuClosing::Gone,
            Some(hold) if hold.reason != AttentionReason::Menu => return MenuClosing::AnswerThere,
            Some(_) => {}
        }
        let chat = Arc::clone(&self.launched.chat);
        match chat.close_menu_as_daemon(&self.launched.live, key()).await {
            Ok(()) => MenuClosing::Closed,
            Err(error) if error.code == ErrorCode::Busy => MenuClosing::AnswerThere,
            Err(error) if error.code == ErrorCode::NotFound => MenuClosing::Gone,
            Err(error) => {
                tracing::warn!(task = self.spec.task, code = %error.code, "a member's menu could not be closed");
                MenuClosing::Failed
            }
        }
    }
}

/// The question put for `hold`, and what 駕駛員 may answer it with.
fn question(hold: &TerminalHold) -> (String, Vec<String>) {
    let what = match hold.reason {
        AttentionReason::Menu => return (menu(hold.prompt.as_ref()), vec![CLOSE_MENU.to_owned()]),
        AttentionReason::Dialog => "a confirmation of its own",
        AttentionReason::Permission => "a permission",
        AttentionReason::Plan => "its plan's approval",
        AttentionReason::Question => "the answer to its question",
        AttentionReason::Elicitation => "the answer to an MCP server's request",
        AttentionReason::Unknown => "an answer",
    };
    let text = format!(
        "Claude Code waits in its terminal for {what}, which only the person can give there."
    );
    (text, Vec::new())
}

fn menu(prompt: Option<&TerminalPrompt>) -> String {
    let mut text =
        "Claude Code shows a menu of its own in its terminal and takes no message until it closes."
            .to_owned();
    let Some(prompt) = prompt else {
        return text;
    };
    if !prompt.title.is_empty() {
        text.push_str(&format!("\nMenu: {}", prompt.title));
    }
    for option in &prompt.options {
        let selected = if option.is_selected {
            " (selected)"
        } else {
            ""
        };
        text.push_str(&format!("\n{}. {}{selected}", option.number, option.text));
    }
    text
}

#[cfg(test)]
mod tests {
    use cm_proto::chat::TerminalOption;
    use pretty_assertions::assert_eq;

    use super::*;

    fn hold(reason: AttentionReason, prompt: Option<TerminalPrompt>) -> TerminalHold {
        TerminalHold {
            since: Timestamp::UNIX_EPOCH,
            reason,
            prompt,
        }
    }

    /// X8DD9AT2.
    #[test]
    fn a_menu_is_put_with_its_title_and_options_and_only_closing_it_answers_it() {
        let prompt = TerminalPrompt {
            title: "Select model".to_owned(),
            options: vec![
                TerminalOption {
                    number: 1,
                    text: "Default (recommended)".to_owned(),
                    is_selected: true,
                },
                TerminalOption {
                    number: 2,
                    text: "Haiku 5.5".to_owned(),
                    is_selected: false,
                },
            ],
        };
        let (text, options) = question(&hold(AttentionReason::Menu, Some(prompt)));
        assert_eq!(
            text,
            "Claude Code shows a menu of its own in its terminal and takes no message until it \
             closes.\nMenu: Select model\n1. Default (recommended) (selected)\n2. Haiku 5.5"
        );
        assert_eq!(options, [CLOSE_MENU]);
        let (unread, options) = question(&hold(AttentionReason::Menu, None));
        assert!(unread.ends_with("until it closes."), "{unread}");
        assert_eq!(options, [CLOSE_MENU]);
    }

    #[test]
    fn what_only_the_person_answers_offers_nothing_to_answer_with() {
        let (text, options) = question(&hold(AttentionReason::Permission, None));
        assert_eq!(
            text,
            "Claude Code waits in its terminal for a permission, which only the person can give \
             there."
        );
        assert!(options.is_empty());
    }
}
