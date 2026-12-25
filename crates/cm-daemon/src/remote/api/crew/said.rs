//! A phone's words before they reach 駕駛員 or a member: held to what the person's are in the app
//! (`crew::words`), their mentions defused.

use cm_model::Provider;
use cm_remote::api::ApiError;

use super::errors::to_phone;
use crate::crew::words;
use crate::remote::api::text::defuse_mentions;

pub(super) fn said(field: &str, text: &str) -> Result<String, ApiError> {
    let text = words::plain(field, text).map_err(|error| to_phone(&error))?;
    Ok(defuse_mentions(&text))
}

/// [`said`] for a goal's conversation, whoever leads it: slash commands are the desktop's alone.
pub(super) fn said_to_lead(text: &str) -> Result<String, ApiError> {
    said_to_lead_as("text", text)
}

/// [`said_to_lead`] of the request's `field`.
pub(super) fn said_to_lead_as(field: &str, text: &str) -> Result<String, ApiError> {
    let text = said(field, text)?;
    if words::no_command(&text, Provider::Claude).is_err() {
        return Err(ApiError::Unsupported {
            what: "slashCommand".to_owned(),
        });
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use cm_remote::api::CrewRefusal;
    use pretty_assertions::assert_eq;

    use super::*;

    #[test]
    fn line_breaks_are_plain_and_mentions_that_reach_out_are_defused() {
        assert_eq!(
            said("text", "one\r\ntwo\rthree\tx").unwrap(),
            "one\ntwo\nthree\tx"
        );
        assert_eq!(
            said("text", "see @/etc/passwd").unwrap(),
            "see @ /etc/passwd"
        );
    }

    #[test]
    fn a_control_character_is_refused_where_it_is() {
        for text in ["\u{7}", "a\u{1b}[201~b", "x\u{0}", "\u{85}"] {
            assert_eq!(
                said("answer", text),
                Err(ApiError::Crew {
                    reason: CrewRefusal::Control,
                    field: Some("answer".to_owned()),
                    line: None
                }),
                "{text:?}"
            );
        }
    }

    #[test]
    fn a_slash_command_never_goes_to_a_lead() {
        for text in ["/clear", " \n/model opus", "\u{feff}/logout", "\r\n/exit"] {
            assert_eq!(
                said_to_lead(text),
                Err(ApiError::Unsupported {
                    what: "slashCommand".to_owned()
                }),
                "{text:?}"
            );
        }
        for words in ["fix /login", "/Users/me/app/out.log says why"] {
            assert_eq!(said_to_lead(words).unwrap(), words);
        }
        assert_eq!(said_to_lead("").unwrap(), "", "pictures alone");
    }
}
