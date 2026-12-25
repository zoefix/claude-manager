//! What is typed into the terminal stays what a person could type: bracketed pastes without
//! control characters, and words that open no mode of the CLI's box (`composerSend.ts`).

const PASTE_START: &str = "\u{1b}[200~";
const PASTE_END: &str = "\u{1b}[201~";

/// The text a person could type: no control character, so nothing leaves the paste.
pub(super) fn sanitize(text: &str) -> String {
    text.chars()
        .filter(|c| !matches!(*c, '\u{0}'..='\u{8}' | '\u{b}'..='\u{1f}' | '\u{7f}'..='\u{9f}'))
        .collect()
}

pub(super) fn pasted(text: &str) -> String {
    format!("{PASTE_START}{}{PASTE_END}", sanitize(text))
}

/// `/` and a name, as the CLI tells its slash commands. A first word with another `/` in it is a
/// path, and what it opens is words.
pub(crate) fn is_command(text: &str) -> bool {
    text.strip_prefix('/')
        .and_then(|rest| rest.split(char::is_whitespace).next())
        .is_some_and(|name| !name.is_empty() && !name.contains('/'))
}

/// Words alone in the box that the CLI takes as `/exit`.
const EXITS: [&str; 6] = ["exit", "quit", ":q", ":q!", ":wq", ":wq!"];

pub(super) fn is_exit(text: &str) -> bool {
    EXITS.contains(&text)
}

/// Words opening the box with `!` or `#` would switch it to bash or memory mode, and a path would
/// open the menu of commands, which takes the Enter; a space won't. A command stays one.
pub(super) fn as_prompt(words: &str) -> String {
    let start = words.trim_start();
    let is_path = start.starts_with('/') && !is_command(start);
    if start.starts_with(['!', '#']) || is_path {
        format!(" {start}")
    } else {
        words.to_owned()
    }
}

/// `@` and a character, after a space or at the start: a mention the CLI reads.
pub(super) fn has_mention(text: &str) -> bool {
    let mut previous = None;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        let is_start = previous.is_none_or(char::is_whitespace);
        if c == '@' && is_start && chars.peek().is_some_and(|next| !next.is_whitespace()) {
            return true;
        }
        previous = Some(c);
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_what_could_open_a_mode_from_opening_it() {
        assert_eq!(as_prompt("  !ls"), " !ls");
        assert_eq!(as_prompt("# note"), " # note");
        assert_eq!(as_prompt("/w/notes.md look"), " /w/notes.md look");
        assert_eq!(as_prompt("/compact now"), "/compact now");
        assert_eq!(as_prompt("plain"), "plain");
    }

    #[test]
    fn tells_a_command_from_words_that_open_with_a_path() {
        for text in [
            "/compact",
            "/clear now",
            "/plugin:skill\nwith words",
            "/mcp__a__b",
        ] {
            assert!(is_command(text), "{text}");
        }
        for text in [
            "",
            "/",
            "/ compact",
            "//",
            "/w/notes.md look",
            "/tmp/",
            "see /compact",
        ] {
            assert!(!is_command(text), "{text}");
        }
    }

    #[test]
    fn tells_the_words_that_leave_the_cli_from_others() {
        for text in EXITS {
            assert!(is_exit(text), "{text}");
        }
        for text in ["Exit", "exit now", "quit\n\nsee you", "logout", ""] {
            assert!(!is_exit(text), "{text}");
        }
    }

    #[test]
    fn finds_mentions_the_cli_would_read() {
        assert!(has_mention("read @src/a.rs"));
        assert!(has_mention("@x"));
        assert!(!has_mention("me@example"));
        assert!(!has_mention("a @ b"));
    }

    #[test]
    fn pastes_nothing_that_could_leave_the_paste() {
        assert_eq!(
            pasted("a\u{1b}[201~b\tc\n"),
            "\u{1b}[200~a[201~b\tc\n\u{1b}[201~"
        );
    }
}
