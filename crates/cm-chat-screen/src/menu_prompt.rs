//! A menu of the CLI's own that holds the terminal's keys (`/model`, `/mcp`, a confirmation),
//! read off the bottom of the terminal for those away from it: its title, its numbered options,
//! and the one the CLI's cursor `❯` is on. There is no TypeScript original: the app shows the
//! terminal itself. What every such menu shows last is what Esc does there; what is above it is
//! read as `confirm_dialog` reads a dialog, and where no rule is drawn over the menu, as `/model`
//! draws its title and what it says of itself just above its options.

use std::sync::LazyLock;

use regex::Regex;

use crate::confirm_dialog;
use crate::js_text;

/// The rows read.
pub const TAIL_ROWS: usize = 40;
/// The most rows read above the footer.
const MAX_MENU_ROWS: usize = 30;
/// What Esc does, as a menu's footer says it: `Esc to cancel`, `esc to go back`.
static ESC: LazyLock<Regex> = LazyLock::new(|| js_text::regex(r"(?i)\besc to ([a-z]+)"));
/// The line the CLI draws above its prompt box and its dialogs.
static RULE: LazyLock<Regex> = LazyLock::new(|| js_text::regex(r"─{8,}"));
/// Esc stops a running turn: the prompt's own hint, not a menu's footer.
const TURN_HINT: &str = "interrupt";
/// Rows of the conversation above a menu: Claude's words and a tool's result.
const SPOKEN: [char; 2] = ['●', '⎿'];
const BOX_BOTTOM: [char; 2] = ['╰', '└'];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MenuPrompt {
    pub title: String,
    /// The numbered options, in order.
    pub options: Vec<MenuOption>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MenuOption {
    pub number: u8,
    /// Its columns, joined by single spaces.
    pub text: String,
    /// The CLI's cursor is on it: Enter would pick it.
    pub is_selected: bool,
}

/// A menu read from the rows above its footer.
struct Read {
    prompt: MenuPrompt,
    /// What is above its title was read too: a rule, the box's `❯` line, a blank row.
    is_bounded: bool,
}

/// The menu the terminal ends with: none unless its last rows say what Esc does.
pub fn menu_at_bottom(screen: &str) -> Option<MenuPrompt> {
    read(&rows_of(screen)).map(|read| read.prompt)
}

/// Whether a `Screen::fresh_tail` holds all `menu_at_bottom` reads: the footer and what is
/// above the menu's title, so that it reads there what it would on the whole tail.
pub fn is_fresh_enough(fresh: &str) -> bool {
    let rows = rows_of(fresh);
    rows.len() >= 2 && read(&rows).is_none_or(|read| read.is_bounded)
}

fn rows_of(screen: &str) -> Vec<&str> {
    let mut rows: Vec<&str> = screen.split('\n').map(unboxed).collect();
    while rows.last() == Some(&"") {
        rows.pop();
    }
    rows
}

/// A row, trimmed, without the sides of a box drawn around it.
fn unboxed(row: &str) -> &str {
    let row = js_text::trim(row);
    let row = row.strip_prefix('│').map_or(row, js_text::trim);
    row.strip_suffix('│').map_or(row, js_text::trim)
}

fn is_footer(row: &str) -> bool {
    ESC.captures_iter(row)
        .last()
        .and_then(|captures| captures.get(1))
        .is_some_and(|word| !word.as_str().eq_ignore_ascii_case(TURN_HINT))
}

/// How many of the last rows the footer takes: the terminal may have wrapped it once.
fn footer_rows(rows: &[&str]) -> Option<usize> {
    let last = rows.len().checked_sub(1)?;
    if is_footer(rows[last]) {
        return Some(1);
    }
    let before = last.checked_sub(1)?;
    is_footer(&format!("{} {}", rows[before], rows[last])).then_some(2)
}

/// A row above which no menu goes on: a rule, the prompt box's line, the conversation. A box's
/// bottom edge is the menu's own.
fn is_edge(row: &str) -> bool {
    is_rule(row) || is_box_line(row) || row.starts_with(SPOKEN)
}

fn is_rule(row: &str) -> bool {
    RULE.is_match(row) && !row.starts_with(BOX_BOTTOM)
}

/// The prompt box's `❯` line, or one it left above the menu: `❯ /model`.
fn is_box_line(row: &str) -> bool {
    row.starts_with('❯') && confirm_dialog::options_of(&[row]).is_empty()
}

fn read(rows: &[&str]) -> Option<Read> {
    let footer = footer_rows(rows)?;
    let end = rows.len() - footer;
    let reach = end.saturating_sub(MAX_MENU_ROWS);
    let edge = (reach..end).rev().find(|&index| is_edge(rows[index]));
    let block = &rows[edge.map_or(reach, |index| index + 1)..end];
    let (title, is_bounded) = match edge {
        // A dialog the CLI draws under a rule starts right under it.
        Some(index) if is_rule(rows[index]) => (block.iter().position(|row| !row.is_empty()), true),
        Some(_) => (untitled_top(block), true),
        None => {
            let top = untitled_top(block);
            (top, top.is_some_and(|top| top > 0))
        }
    };
    let from = title.unwrap_or(block.len());
    let options = confirm_dialog::options_of(&block[from..])
        .into_iter()
        .filter_map(|option| {
            Some(MenuOption {
                number: option.number.parse().ok()?,
                text: js_text::collapse_spaces(option.text),
                is_selected: option.is_selected,
            })
        })
        .collect();
    Some(Read {
        prompt: MenuPrompt {
            title: title.map(|top| block[top].to_owned()).unwrap_or_default(),
            options,
        },
        is_bounded,
    })
}

/// Where a menu drawn without a rule starts: the first of the rows just above its options, or
/// above its footer when it has none, as `/model` puts its title and what it says of itself.
fn untitled_top(block: &[&str]) -> Option<usize> {
    let options_end = block
        .iter()
        .rposition(|row| !confirm_dialog::options_of(&[row]).is_empty());
    let mut index = match options_end {
        Some(last) => {
            let mut first = last;
            while first > 0 && !block[first - 1].is_empty() {
                first -= 1;
            }
            // The rows over the options belong to them unless an option comes first.
            if confirm_dialog::options_of(&[block[first]]).is_empty() {
                return Some(first);
            }
            first
        }
        None => block.len(),
    };
    while index > 0 && block[index - 1].is_empty() {
        index -= 1;
    }
    let bottom = index;
    while index > 0 && !block[index - 1].is_empty() {
        index -= 1;
    }
    (index < bottom).then_some(index)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::confirm_dialog::screens::{effort_dialog, joined, permission, prompt, rule};

    fn option(number: u8, text: &str, is_selected: bool) -> MenuOption {
        MenuOption {
            number,
            text: text.to_owned(),
            is_selected,
        }
    }

    fn model_dialog() -> Vec<String> {
        [
            "Welcome",
            "",
            "● Done.",
            "",
            " Select model",
            " Switch between Claude models. Your pick becomes the default for new sessions. For",
            " other/previous model names, specify with --model.",
            "",
            " ❯ 1. Default (recommended) ✔  Opus 5.5 · Best for everyday, complex tasks",
            "   2. Opus 5.5                 For complex work and everyday tasks",
            "   3. Haiku 5.5                Fastest for quick answers · $0.10/$0.50 per Mtok",
            "   ▸  More models",
            "",
            " ◐ Medium effort (default) ←/→ to adjust",
            "",
            " Enter to set as default · s to use this session only · Esc to cancel",
            "",
        ]
        .map(str::to_owned)
        .to_vec()
    }

    #[test]
    fn reads_a_dialog_under_a_rule_with_the_option_the_cursor_is_on() {
        assert_eq!(
            menu_at_bottom(&joined(&effort_dialog("low"))),
            Some(MenuPrompt {
                title: "Change effort level?".to_owned(),
                options: vec![
                    option(1, "Yes, switch to low", true),
                    option(2, "No, go back", false),
                ],
            })
        );
        let read = menu_at_bottom(&joined(&permission())).expect("a menu");
        assert_eq!(read.title, "Bash command");
        assert_eq!(read.options.len(), 3);
    }

    #[test]
    fn reads_the_model_menu_from_the_rows_over_its_options_without_the_conversation() {
        let read = menu_at_bottom(&joined(&model_dialog())).expect("a menu");
        assert_eq!(read.title, "Select model");
        assert_eq!(
            read.options,
            vec![
                option(
                    1,
                    "Default (recommended) ✔ Opus 5.5 · Best for everyday, complex tasks",
                    true
                ),
                option(2, "Opus 5.5 For complex work and everyday tasks", false),
                option(
                    3,
                    "Haiku 5.5 Fastest for quick answers · $0.10/$0.50 per Mtok",
                    false
                ),
            ]
        );
    }

    #[test]
    fn reads_a_menu_under_the_command_that_opened_it_and_a_lowercase_footer() {
        let rows = [
            "❯ /mcp",
            "",
            " Manage MCP servers",
            " 2 servers",
            "",
            " ❯ 1. github · ✔ connected",
            "   2. files · ✘ failed",
            "",
            " ↑/↓ to select · enter to confirm · esc to go back",
        ];
        let read = menu_at_bottom(&rows.join("\n")).expect("a menu");
        assert_eq!(read.title, "Manage MCP servers");
        assert_eq!(
            read.options,
            vec![
                option(1, "github · ✔ connected", true),
                option(2, "files · ✘ failed", false),
            ]
        );
    }

    #[test]
    fn reads_a_menu_drawn_in_a_box_and_a_footer_the_terminal_wrapped() {
        let boxed = [
            "╭──────────────────────────────╮",
            "│ Settings                     │",
            "│ ❯ 1. Theme                   │",
            "│   2. Output style            │",
            "╰──────────────────────────────╯",
            " Enter to change · Esc to exit",
        ];
        let read = menu_at_bottom(&boxed.join("\n")).expect("a menu");
        assert_eq!(read.title, "Settings");
        assert_eq!(
            read.options,
            vec![option(1, "Theme", true), option(2, "Output style", false)]
        );
        let wrapped = [&boxed[..4], &["", " Enter to change · Esc", " to exit"][..]].concat();
        let read = menu_at_bottom(&wrapped.join("\n")).expect("a menu");
        assert_eq!(read.title, "Settings");
        assert_eq!(read.options.len(), 2);
    }

    #[test]
    fn keeps_a_title_without_options() {
        let rows = [
            "● Done.",
            "",
            " Status",
            " Version 2.1.400",
            "",
            " Esc to cancel",
        ];
        assert_eq!(
            menu_at_bottom(&rows.join("\n")),
            Some(MenuPrompt {
                title: "Status".to_owned(),
                options: Vec::new(),
            })
        );
    }

    #[test]
    fn finds_none_when_the_terminal_ends_with_the_prompt_box_or_a_turn() {
        assert_eq!(menu_at_bottom(&joined(&prompt())), None);
        let turn = [
            rule(),
            "❯ ".to_owned(),
            rule(),
            "✻ Thinking… (esc to interrupt)".to_owned(),
        ];
        assert_eq!(menu_at_bottom(&joined(&turn)), None);
        assert_eq!(menu_at_bottom(""), None);
    }

    #[test]
    fn trusts_fresh_rows_only_with_what_is_above_the_title() {
        let model = model_dialog();
        let whole = joined(&model);
        assert!(is_fresh_enough(&whole));
        let options_only = joined(&model[8..]);
        assert!(!is_fresh_enough(&options_only));
        assert!(is_fresh_enough(&joined(&model[3..])));
        assert!(is_fresh_enough(&joined(&effort_dialog("low")[2..])));
        assert!(is_fresh_enough(&joined(&prompt())));
        assert!(!is_fresh_enough("Esc to cancel"));
    }
}
