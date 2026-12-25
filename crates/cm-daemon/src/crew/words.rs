//! The person's words before they reach a conversation, from the app or a phone, held to what its
//! box takes: line breaks and tabs and no other control character. A word it refuses would stand
//! at the head of the goal's queue for good, before everything said after it.

use cm_chat_proto::is_slash_command;
use cm_model::Provider;
use cm_proto::ApiError;

use super::directory::validate::invalid;

/// `text` with its line breaks made plain and no byte order mark, which JavaScript trims as a
/// space and Rust does not.
fn unified(text: &str) -> String {
    text.replace("\r\n", "\n")
        .replace('\r', "\n")
        .replace('\u{feff}', "")
}

fn is_key(character: char) -> bool {
    character.is_control() && !matches!(character, '\n' | '\t')
}

/// `text` as a conversation takes it; refused with a control character in it.
pub(crate) fn plain(field: &str, text: &str) -> Result<String, ApiError> {
    let text = unified(text);
    if text.chars().any(is_key) {
        return Err(invalid(
            field,
            "control",
            format!("{field} has control characters"),
        ));
    }
    Ok(text)
}

/// Whether a conversation with `lead` would take `text` for a command. What opens with a path is
/// words.
fn is_command(text: &str, lead: Provider) -> bool {
    match lead {
        Provider::Claude => is_slash_command(text),
        Provider::Codex => cm_chat::codex::is_command(text),
    }
}

/// Refuses what the conversation of a goal that `lead` pilots would take for a command: only a
/// conversation that runs takes those.
pub(crate) fn no_command(text: &str, lead: Provider) -> Result<(), ApiError> {
    if is_command(text, lead) {
        return Err(ApiError::invalid_request(
            "a slash command goes to the goal's conversation, not to the goal",
        )
        .with_param("reason", "command"));
    }
    Ok(())
}

/// [`no_command`] for the words a goal begins with. Those that a conversation with Codex takes
/// for a command read like a goal, and are said to it as words ([`takeable`]).
pub(crate) fn no_command_first(text: &str, lead: Provider) -> Result<(), ApiError> {
    match lead {
        Provider::Claude => no_command(text, lead),
        Provider::Codex => Ok(()),
    }
}

/// Words kept before they were held to this, or for another lead, as a conversation with `lead`
/// takes them all the same.
pub(crate) fn takeable(text: &str, lead: Provider, has_pictures: bool) -> String {
    let mut text = unified(text);
    text.retain(|character| !is_key(character));
    if is_command(&text, lead) {
        return format!("[Claude Manager] {}", text.trim_start());
    }
    if text.trim().is_empty() && !has_pictures {
        return "[Claude Manager] The message had no words in it.".to_owned();
    }
    text
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    #[test]
    fn line_breaks_are_plain_and_a_control_character_is_refused_where_it_is() {
        assert_eq!(
            plain("text", "\u{feff}one\r\ntwo\rthree\tx").unwrap(),
            "one\ntwo\nthree\tx"
        );
        for text in ["\u{7}", "a\u{1b}[201~b", "x\u{0}", "\u{85}"] {
            let error = plain("answer", text).unwrap_err();
            assert_eq!(
                (error.param("field"), error.param("reason")),
                (Some("answer"), Some("control")),
                "{text:?}"
            );
        }
    }

    #[test]
    fn a_command_is_not_said_to_a_goal() {
        let refused = |text: &str, lead: Provider| {
            let refused = no_command(text, lead).err();
            refused.map(|error| error.param("reason").unwrap().to_owned())
        };
        for (lead, commands) in [
            (Provider::Claude, ["/clear", " \n/model opus"]),
            (Provider::Codex, ["/compact", " \n/review the last change"]),
        ] {
            for text in commands {
                let reason = refused(text, lead);
                assert_eq!(reason.as_deref(), Some("command"), "{text:?}");
            }
            for words in ["", "fix /login", "/Users/me/app/out.log says why"] {
                assert_eq!(refused(words, lead), None, "{words:?}");
            }
        }
        // Those of another agent's are words.
        assert_eq!(refused("/clear", Provider::Codex), None);
    }

    #[test]
    fn a_goal_may_begin_with_what_a_codex_would_take_for_a_command() {
        let text = "/review the last change";
        assert!(no_command_first(text, Provider::Claude).is_err());
        assert!(no_command_first(text, Provider::Codex).is_ok());
        assert_eq!(
            takeable(text, Provider::Codex, false),
            "[Claude Manager] /review the last change"
        );
    }

    #[test]
    fn what_was_kept_before_goes_in_as_words() {
        for lead in Provider::ALL {
            let takeable = |text: &str| takeable(text, lead, false);
            assert_eq!(takeable("ring\u{7}\r\nit"), "ring\nit");
            assert_eq!(takeable("/srv/site/ is empty"), "/srv/site/ is empty");
            assert!(takeable("\u{1b}").contains("no words"));
        }
        assert_eq!(takeable("", Provider::Claude, true), "");
        for (lead, kept, said) in [
            (
                Provider::Claude,
                "\u{feff}/clear",
                "[Claude Manager] /clear",
            ),
            (Provider::Codex, "\u{feff}/clear", "/clear"),
            (Provider::Codex, "/compact", "[Claude Manager] /compact"),
        ] {
            assert_eq!(takeable(kept, lead, false), said);
        }
    }
}
