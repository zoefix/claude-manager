//! The commands the app has for a conversation with Codex. The server knows none: `/compact` and
//! `/review` are requests of their own there, and a skill goes along with a message. Whatever
//! else begins with a slash is plain words.

mod review;
mod skills;

use serde_json::Value;

use review::Target;
pub(super) use review::typed;
pub(super) use skills::{Skills, with_skills};

const COMPACT: &str = "compact";
const REVIEW: &str = "review";
/// The commands of the app's own that go as a message does, for the menu.
pub(super) const COMMANDS: [&str; 2] = [COMPACT, REVIEW];

/// What a message has the server do instead of being said.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Order {
    Compact,
    Review(Target),
}

impl Order {
    /// Whether an official item is of the turn that comes of it: nothing else there tells whose
    /// it is.
    pub(super) fn is_begun_by(&self, item: &Value) -> bool {
        let kind = match self {
            Self::Compact => "contextCompaction",
            Self::Review(_) => "enteredReviewMode",
        };
        super::wire::text(item, "type") == Some(kind)
    }
}

/// What the person's `words`, alone in their message, have the server do; none for words to say.
/// `/compact` takes no others, as in Codex's own terminal.
pub(super) fn order_of(words: &str) -> Option<Order> {
    let (name, rest) = command_of(words)?;
    match name {
        COMPACT if rest.is_empty() => Some(Order::Compact),
        REVIEW => Some(Order::Review(Target::read(rest))),
        _ => None,
    }
}

/// Whether a conversation with Codex takes `words`, alone in a message, for a command rather than
/// for words to say.
pub fn is_command(words: &str) -> bool {
    order_of(words).is_some()
}

/// The name behind the slash `words` begin with, and what follows it.
fn command_of(words: &str) -> Option<(&str, &str)> {
    let words = words.trim().strip_prefix('/')?;
    let end = words.find(char::is_whitespace).unwrap_or(words.len());
    let (name, rest) = words.split_at(end);
    (!name.is_empty()).then(|| (name, rest.trim_start()))
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    #[test]
    fn takes_the_commands_it_has_and_no_others() {
        assert_eq!(order_of("/compact"), Some(Order::Compact));
        assert_eq!(order_of(" /compact\n"), Some(Order::Compact));
        assert_eq!(
            order_of("/review"),
            Some(Order::Review(Target::Uncommitted))
        );
        assert!(is_command("/compact") && is_command("/review the last change"));
        for words in [
            "",
            "/",
            "/ compact",
            "/compact but keep the interface",
            "/Compact",
            "/compacted",
            "/reviews",
            "/review/notes.md",
            "/clear",
            "/tidy this",
            "/home/me/app",
            "compact",
            "please /compact",
        ] {
            assert_eq!(order_of(words), None, "{words}");
            assert!(!is_command(words), "{words}");
        }
    }

    #[test]
    fn knows_its_turn_by_what_it_begins_with() {
        let item = |kind: &str| serde_json::json!({ "type": kind, "id": "one" });
        let review = Order::Review(Target::Uncommitted);
        assert!(Order::Compact.is_begun_by(&item("contextCompaction")));
        assert!(review.is_begun_by(&item("enteredReviewMode")));
        assert!(!review.is_begun_by(&item("contextCompaction")));
        assert!(!Order::Compact.is_begun_by(&item("userMessage")));
        assert!(!Order::Compact.is_begun_by(&Value::Null));
    }
}
