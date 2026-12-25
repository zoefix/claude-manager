//! Claude Code's folder trust prompt, which it shows before anything else in a folder nobody
//! told it to trust, and where its cursor is. The daemon answers it only for the
//! conversations the crew runs itself (`docs/crew.md`〈執行〉); an ordinary chat leaves it to the person.
//!
//! - 2.1.356 to 2.1.358: its title asks, `Trust this folder?`, `Trust this repository?` or, where
//!   the home folder is a repository, `Trust this repository and your home folder?`. The options
//!   are unnumbered, No first and the cursor on it: `No, exit`, then `Yes, I trust this folder`,
//!   in the title's words. The program holds more such words than it was seen to show, so what
//!   counts is how they begin.
//! - 2.1.332 (`TrustDialog`): titled `Accessing workspace:`, asking "Quick safety check: Is this
//!   a project you created or one you trust? …", its options unnumbered with No first and the
//!   cursor on it: `No, exit` (or `No, continue without these permissions` when the folder
//!   declares permissions), then `Yes, I trust this folder`. It refuses keys for a moment after
//!   it opens.
//! - Older: "Do you trust the files in this folder?", `1. Yes, proceed` and `2. No, exit`.

use crate::js_text;

/// The rows read: the whole prompt with a folder's warnings above its options.
pub const TAIL_ROWS: usize = 40;

/// How a title that asks begins.
const TITLE: &str = "Trust this ";
const CURRENT_QUESTION: &str = "Quick safety check:";
const CURRENT_TITLE: &str = "Accessing workspace:";
const OLD_QUESTION: &str = "Do you trust the files in this folder?";
const OLD_TRUST: &str = "Yes, proceed";
/// How the options begin: the one that trusts, and the one that does not.
const TRUST: &str = "Yes, I trust this ";
const DECLINE: &str = "No, ";
/// The options that trust the folder, or the repository it is in, and nothing beside.
const TRUST_NO_MORE: [&str; 4] = [
    "Yes, I trust this folder",
    "Yes, I trust this folder and its repository",
    "Yes, I trust this repository",
    OLD_TRUST,
];

/// Which of the CLI's prompts it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrustWording {
    /// A title that asks, since 2.1.356: `Trust this folder?`.
    Titled(String),
    /// 2.1.332's `Accessing workspace:`.
    Current,
    /// `Do you trust the files in this folder?`.
    Old,
}

/// The prompt as the screen shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrustPrompt {
    pub wording: TrustWording,
    /// Its options as drawn, top down; none while they are not drawn yet.
    pub options: Vec<String>,
    /// The option the cursor (`❯`) is on, by index.
    pub cursor: Option<usize>,
}

impl TrustPrompt {
    /// What it asks, in the CLI's words.
    pub fn question(&self) -> &str {
        match &self.wording {
            TrustWording::Titled(title) => title,
            TrustWording::Current => "Is this a project you created or one you trust?",
            TrustWording::Old => OLD_QUESTION,
        }
    }

    /// The option that trusts the folder, by index. One that trusts more, as the home folder
    /// too, is only the person's to take.
    pub fn trust(&self) -> Option<usize> {
        self.options
            .iter()
            .position(|option| TRUST_NO_MORE.contains(&option.as_str()))
    }

    /// Whether the cursor is on the option that trusts the folder.
    pub fn is_on_trust(&self) -> bool {
        self.cursor
            .is_some_and(|cursor| Some(cursor) == self.trust())
    }

    /// The arrow keys that take the cursor onto the option that trusts the folder, in order:
    /// none when it is there already; `None` when where either is cannot be told.
    pub fn moves_to_trust(&self) -> Option<Vec<&'static [u8]>> {
        let (cursor, trust) = (self.cursor?, self.trust()?);
        let key = if trust > cursor {
            crate::input::ARROW_DOWN
        } else {
            crate::input::ARROW_UP
        };
        Some(vec![key; cursor.abs_diff(trust)])
    }
}

/// A row without the box a prompt may be drawn in, nor the spaces around it.
fn unboxed(row: &str) -> &str {
    js_text::trim(js_text::trim(row).trim_matches('│'))
}

fn is_trust(option: &str) -> bool {
    option.starts_with(TRUST) || option == OLD_TRUST
}

fn is_decline(option: &str) -> bool {
    option.starts_with(DECLINE)
}

/// An option row's text and whether the cursor is on it; `None` for any other row.
fn option_of(row: &str) -> Option<(&str, bool)> {
    let row = unboxed(row);
    let (row, has_cursor) = match row.strip_prefix('❯') {
        Some(rest) => (js_text::trim(rest), true),
        None => (row, false),
    };
    let text = match row.split_once(". ") {
        Some((number, rest))
            if !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()) =>
        {
            js_text::trim(rest)
        }
        _ => row,
    };
    (is_trust(text) || is_decline(text)).then_some((text, has_cursor))
}

/// The prompt whose question `row` begins.
fn wording_of(row: &str) -> Option<TrustWording> {
    let row = unboxed(row);
    if row.starts_with(CURRENT_QUESTION) || row == CURRENT_TITLE {
        Some(TrustWording::Current)
    } else if row.contains(OLD_QUESTION) {
        Some(TrustWording::Old)
    } else if row.starts_with(TITLE) && row.ends_with('?') {
        Some(TrustWording::Titled(row.to_owned()))
    } else {
        None
    }
}

/// The trust prompt `screen` shows, if it shows one: its question and the options under it.
pub fn trust_prompt(screen: &str) -> Option<TrustPrompt> {
    let rows: Vec<&str> = screen.split('\n').collect();
    let (asked, wording) = rows
        .iter()
        .enumerate()
        .find_map(|(index, row)| Some((index, wording_of(row)?)))?;
    let mut options: Vec<String> = Vec::new();
    let mut cursor = None;
    for (text, has_cursor) in rows[asked..].iter().filter_map(|row| option_of(row)) {
        if has_cursor {
            cursor = Some(options.len());
        }
        options.push(text.to_owned());
    }
    // Anybody may write a line like the title: once there are options, both must be there.
    let has = |is_one: fn(&str) -> bool| options.iter().any(|option| is_one(option));
    let is_whole = options.is_empty() || (has(is_trust) && has(is_decline));
    if matches!(wording, TrustWording::Titled(_)) && !is_whole {
        return None;
    }
    Some(TrustPrompt {
        wording,
        options,
        cursor,
    })
}

/// Whether a `Screen::fresh_tail` holds the prompt's question: then it holds everything under
/// it, its options too.
pub fn is_fresh_enough(fresh: &str) -> bool {
    fresh.split('\n').any(|row| wording_of(row).is_some())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Screen;
    use crate::input::{ARROW_DOWN, ARROW_UP};

    fn rule() -> String {
        format!(" {}", "─".repeat(100))
    }

    /// 2.1.332's prompt at 100 columns, cursor on its first option, as the terminal shows it.
    fn current(cancel: &str, warnings: &[&str]) -> String {
        let mut rows = vec![
            rule(),
            " Accessing workspace:".to_owned(),
            String::new(),
            " /Volumes/Data/test".to_owned(),
            String::new(),
            " Quick safety check: Is this a project you created or one you trust? (Like your own code, a"
                .to_owned(),
            " well-known open source project, or work from your team). If not, take a moment to review"
                .to_owned(),
            " what's in this folder first.".to_owned(),
            String::new(),
            " Claude Code'll be able to read, edit, and execute files here.".to_owned(),
        ];
        rows.extend(warnings.iter().map(|warning| format!(" {warning}")));
        rows.extend([
            String::new(),
            " Security guide".to_owned(),
            String::new(),
            format!(" ❯ {cancel}"),
            "   Yes, I trust this folder".to_owned(),
            String::new(),
            " Enter to confirm · Esc to cancel".to_owned(),
        ]);
        rows.join("\n")
    }

    /// `text` from `column` on, each word moved to its place.
    fn placed(column: usize, text: &str) -> String {
        let mut at = column;
        let words = text.split(' ').map(|word| {
            let placed = format!("\u{1b}[{at}G{word}");
            at += word.chars().count() + 1;
            placed
        });
        words.collect()
    }

    /// What 2.1.358 printed, recorded 120 columns wide, for a folder of `about`: its title, the
    /// rows between that and the options, and its Yes.
    fn printed((title, about, yes): (&str, &[&str], &str)) -> String {
        let rule = "─".repeat(120);
        let mut said = format!(
            "\u{1b}7\u{1b}[r\u{1b}8\u{1b}[?25h\u{1b}[?25l\u{1b}[?2004h\u{1b}[?2031h\u{1b}[?1004h\r\r\n\
             \u{1b}[38;5;220m{rule}\u{1b}[39m\r\r\n\
             \u{1b}[2G\u{1b}[38;5;220m\u{1b}[1m{}\u{1b}[22m\u{1b}[39m\r\r\n\r\r\n",
            placed(2, title).trim_start_matches("\u{1b}[2G"),
        );
        for row in about {
            said.push_str(&placed(2, row));
            said.push_str("\r\r\n");
        }
        let no = placed(4, "No, exit");
        let yes = placed(4, yes);
        let footer = placed(2, "enter to confirm · esc to cancel");
        said + &format!(
            "\r\r\n\u{1b}[2G\u{1b}[38;5;153m❯{no}\u{1b}[39m\r\r\n{yes}\r\r\n\r\r\n\
             \u{1b}[38;5;248m{footer}\u{1b}[39m\r\r\n\u{1b}[1C\u{1b}[4A\u{1b}[>0q\u{1b}[?u\u{1b}]7501;?\u{7}\u{1b}[c"
        )
    }

    fn old() -> String {
        [
            "╭──────────────────────────────────────────────────────────────╮",
            "│                                                              │",
            "│ Do you trust the files in this folder?                       │",
            "│                                                              │",
            "│ /Volumes/Data/test                                           │",
            "│                                                              │",
            "│ Claude Code may read files in this folder. Reading untrusted │",
            "│ files may lead Claude Code to behave in unexpected ways.     │",
            "│                                                              │",
            "│ ❯ 1. Yes, proceed                                            │",
            "│   2. No, exit                                                │",
            "│                                                              │",
            "╰──────────────────────────────────────────────────────────────╯",
            "   Enter to confirm · Esc to exit",
        ]
        .join("\n")
    }

    #[test]
    fn reads_2_1_332s_prompt_with_the_cursor_on_no() {
        let prompt = trust_prompt(&current("No, exit", &[])).unwrap();
        assert_eq!(prompt.wording, TrustWording::Current);
        assert_eq!(prompt.options, ["No, exit", "Yes, I trust this folder"]);
        assert_eq!(prompt.cursor, Some(0));
        assert_eq!(prompt.trust(), Some(1));
        assert!(!prompt.is_on_trust());
        assert_eq!(prompt.moves_to_trust(), Some(vec![ARROW_DOWN]));
    }

    #[test]
    fn reads_it_for_a_folder_that_declares_permissions() {
        let screen = current(
            "No, continue without these permissions",
            &[
                "⚠ This folder pre-approves 2 tool permissions in .claude/settings.json:",
                "  Bash(npm test), Read",
                "These will apply without asking. Only proceed if you trust this configuration.",
            ],
        );
        let prompt = trust_prompt(&screen).unwrap();
        assert_eq!(
            prompt.options,
            [
                "No, continue without these permissions",
                "Yes, I trust this folder"
            ]
        );
        assert_eq!(prompt.moves_to_trust(), Some(vec![ARROW_DOWN]));
    }

    const HERE: &str = "/Users/me/app";
    const RISK: &str = "Files here can run code without asking. Learn more: https://code.claude.com/docs/en/permissions";
    const HOME: (&str, &[&str], &str) = (
        "Trust this repository and your home folder?",
        &["/home/me", "Opened from /home/me/app", "", RISK],
        "Yes, I trust this repository and my home folder",
    );

    /// The rows 2.1.358 shows for `asked`, off a terminal it was printed to.
    fn shown(asked: (&str, &[&str], &str)) -> String {
        let mut screen = Screen::new(120, 40).unwrap();
        screen.feed(printed(asked).as_bytes());
        screen.tail(TAIL_ROWS)
    }

    #[test]
    fn reads_2_1_358s_prompt_in_each_of_its_wordings() {
        let folder: (&str, &[&str], &str) = (
            "Trust this folder?",
            &[HERE, "", RISK],
            "Yes, I trust this folder",
        );
        let home: (&str, &[&str], &str) = (
            "Trust this folder?",
            &[
                "/home/me",
                "",
                "This is your home folder, so Yes lasts for this session only.",
                RISK,
            ],
            "Yes, I trust this folder",
        );
        let worktree: (&str, &[&str], &str) = (
            "Trust this repository?",
            &[HERE, "Opened from /Users/me/beside", "", RISK],
            "Yes, I trust this repository",
        );
        // In the program, never seen.
        let its_repository: (&str, &[&str], &str) = (
            "Trust this folder?",
            &[HERE, "", RISK],
            "Yes, I trust this folder and its repository",
        );
        for asked in [folder, home, worktree, its_repository] {
            let (title, _, yes) = asked;
            let screen = shown(asked);
            assert!(is_fresh_enough(&screen), "{screen}");
            let prompt = trust_prompt(&screen).unwrap();
            assert_eq!(prompt.wording, TrustWording::Titled(title.to_owned()));
            assert_eq!(prompt.question(), title);
            assert_eq!(prompt.options, ["No, exit", yes]);
            assert_eq!(prompt.cursor, Some(0));
            assert!(!prompt.is_on_trust());
            assert_eq!(prompt.moves_to_trust(), Some(vec![ARROW_DOWN]));

            let on_yes = screen.replace(" ❯ No", "   No").replace("   Yes", " ❯ Yes");
            let prompt = trust_prompt(&on_yes).unwrap();
            assert!(prompt.is_on_trust(), "{on_yes}");
            assert_eq!(prompt.moves_to_trust(), Some(Vec::new()));
        }
    }

    #[test]
    fn leaves_one_that_trusts_the_home_folder_too_to_the_person() {
        let screen = shown(HOME);
        let mut prompt = trust_prompt(&screen).unwrap();
        assert_eq!(prompt.question(), HOME.0);
        assert_eq!(prompt.options, ["No, exit", HOME.2]);
        for cursor in [0, 1] {
            prompt.cursor = Some(cursor);
            assert_eq!(prompt.trust(), None);
            assert!(!prompt.is_on_trust());
            assert_eq!(prompt.moves_to_trust(), None);
        }
        // Cut into rows where the terminal is narrow, it is not taken for one of the others.
        for (columns, title, yes) in [
            (
                40,
                " Trust this repository and your home\n folder?",
                "   Yes, I trust this repository and my\n   home folder",
            ),
            (
                33,
                " Trust this repository and your\n home folder?",
                "   Yes, I trust this repository\n   and my home folder",
            ),
        ] {
            let narrow = format!("{title}\n\n /home/me\n\n ❯ No, exit\n{yes}\n");
            let moves = trust_prompt(&narrow).and_then(|prompt| prompt.moves_to_trust());
            assert_eq!(moves, None, "{columns} columns");
        }
    }

    #[test]
    fn takes_a_title_for_the_prompt_only_with_both_its_options() {
        // Not drawn whole yet.
        let drawing = trust_prompt(" Trust this folder?\n\n /Users/me/app").unwrap();
        assert!(drawing.options.is_empty());
        assert_eq!(drawing.moves_to_trust(), None);
        let title = " Trust this folder?";
        for said in [
            format!("{title}\n No, it came from a stranger."),
            format!("{title}\n Yes, I trust this folder"),
            format!("> {title}\n ❯ No, exit\n   Yes, I trust this folder"),
            " Trust this folder\n ❯ No, exit\n   Yes, I trust this folder".to_owned(),
        ] {
            assert_eq!(trust_prompt(&said), None, "{said}");
        }
    }

    #[test]
    fn reads_the_old_prompt_whose_cursor_starts_on_yes() {
        let prompt = trust_prompt(&old()).unwrap();
        assert_eq!(prompt.wording, TrustWording::Old);
        assert_eq!(prompt.options, ["Yes, proceed", "No, exit"]);
        assert!(prompt.is_on_trust());
        assert_eq!(prompt.moves_to_trust(), Some(Vec::new()));
        // The fixture the remote chats replay, as the old CLI printed it.
        let printed =
            "\n Do you trust the files in this folder?\n ❯ 1. Yes, proceed\n   2. No, exit\n";
        assert!(trust_prompt(printed).unwrap().is_on_trust());
    }

    #[test]
    fn moves_up_when_yes_is_above_the_cursor() {
        let prompt = TrustPrompt {
            wording: TrustWording::Old,
            options: vec!["Yes, proceed".into(), "No, exit".into()],
            cursor: Some(1),
        };
        assert_eq!(prompt.moves_to_trust(), Some(vec![ARROW_UP]));
    }

    #[test]
    fn tells_a_prompt_still_drawing_or_drawn_otherwise_apart() {
        let half: String = current("No, exit", &[])
            .split('\n')
            .take(8)
            .collect::<Vec<_>>()
            .join("\n");
        let drawing = trust_prompt(&half).unwrap();
        assert!(drawing.options.is_empty());
        assert_eq!(drawing.moves_to_trust(), None, "nothing to move yet");
        let reworded = current("No, exit", &[]).replace("Yes, I trust this folder", "Trust it");
        let unknown = trust_prompt(&reworded).unwrap();
        assert_eq!(unknown.trust(), None);
        assert_eq!(unknown.moves_to_trust(), None);
        let no_cursor = current("No, exit", &[]).replace("❯", " ");
        assert_eq!(trust_prompt(&no_cursor).unwrap().moves_to_trust(), None);
    }

    #[test]
    fn finds_none_on_the_prompt_box_or_a_conversation_quoting_it() {
        let prompt = format!("{}\n ❯ \n{}\n  ? for shortcuts", rule(), rule());
        assert_eq!(trust_prompt(&prompt), None);
        let quoted = "> Is \"Yes, I trust this folder\" what it asks?\n No, exit is the other one";
        assert_eq!(trust_prompt(quoted), None);
    }

    #[test]
    fn reads_it_through_the_terminal_as_the_cli_draws_it() {
        let mut screen = Screen::new(100, 30).unwrap();
        let drawn = format!(
            "\u{1b}[H\u{1b}[2J{}",
            current("No, exit", &[]).replace('\n', "\r\n")
        );
        screen.feed(drawn.as_bytes());
        let tail = screen.tail(TAIL_ROWS);
        assert!(is_fresh_enough(&tail));
        assert_eq!(trust_prompt(&tail).unwrap().cursor, Some(0));
    }
}
