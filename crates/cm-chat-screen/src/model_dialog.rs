//! `modelDialog.ts`: the models `/model` lists, with their versions and what they are for.

use std::collections::HashSet;
use std::sync::LazyLock;

use regex::Regex;

use crate::js_text;

/// The rows `modelDialog.ts` reads.
pub const TAIL_ROWS: usize = 40;
const TITLE: &str = "Select model";
/// In lower case: `Esc to cancel` until 2.1.340, `esc to cancel` since 2.1.341.
const FOOTER_END: &str = "esc to cancel";

static ROW: LazyLock<Regex> =
    LazyLock::new(|| js_text::regex(r"^[{S}]*(?:❯[{S}]*)?[0-9]+\.[{S}]+([^{S}]{D}*)$"));
/// `Fable 5.2   For your toughest challenges`: the name, then what it is for.
static NAMED_ROW: LazyLock<Regex> = LazyLock::new(|| {
    js_text::regex(
        r"^([A-Z][A-Za-z]* [0-9]+(?:\.[0-9]+)?)([{S}]*\([^)]*\))?[{S}]*✔?(?:[{S}]{2,}([^{S}]{D}*))?$",
    )
});
/// `Fable   Fable 5.1 · Most capable…`: the alias to pass, then the name and what it is for.
static ALIASED_ROW: LazyLock<Regex> = LazyLock::new(|| {
    js_text::regex(r"^([A-Za-z][A-Za-z0-9_-]*)([{S}]*\([^)]*\))?[{S}]*✔?[{S}]+([^{S}]{D}*)$")
});
static CONTINUATION: LazyLock<Regex> = LazyLock::new(|| js_text::regex(r"^[{S}]{8,}[^{S}]"));
static MODEL_NAME: LazyLock<Regex> =
    LazyLock::new(|| js_text::regex(r"^[A-Z][A-Za-z]* [0-9]+(?:\.[0-9]+)?$"));

/// `ModelChoice` of `modelCatalog.ts`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelChoice {
    /// What the CLI takes for it: the alias the row shows, or else its family, `fable`.
    pub value: String,
    pub name: String,
    pub description: Option<String>,
}

/// Whether the dialog is open, as `waitForDialog` tells before it reads it or presses Esc.
pub fn is_open(tail: &str) -> bool {
    tail.contains(TITLE)
}

/// Whether the dialog is what the terminal ends with: its title in `tail` and its footer, which
/// ends `Esc to cancel` in either case, the last row. Stricter than `is_open`, which a title left
/// in the history above a closed dialog also passes.
pub fn is_drawn(tail: &str) -> bool {
    let last = tail
        .split('\n')
        .rev()
        .map(js_text::trim)
        .find(|row| !row.is_empty());
    is_open(tail) && last.is_some_and(|row| row.to_ascii_lowercase().ends_with(FOOTER_END))
}

/// Whether a `Screen::fresh_tail` holds the dialog's title. `parse_model_dialog` reads only from
/// the last title down, so it then concludes on it what it would on the whole tail.
pub fn is_fresh_enough(fresh: &str) -> bool {
    is_open(fresh)
}

struct Row {
    value: String,
    name: String,
    is_variant: bool,
    text: String,
}

fn row_of(rest: &str) -> Option<Row> {
    if let Some(named) = NAMED_ROW.captures(rest)
        && let Some(name) = named.get(1)
    {
        let name = name.as_str();
        return Some(Row {
            value: name.split(' ').next().unwrap_or_default().to_lowercase(),
            name: name.to_owned(),
            is_variant: named.get(2).is_some(),
            text: named.get(3).map_or("", |text| text.as_str()).to_owned(),
        });
    }
    let aliased = ALIASED_ROW.captures(rest)?;
    let alias = aliased.get(1)?;
    let mut parts = aliased.get(3).map_or("", |text| text.as_str()).split(" · ");
    let name = parts.next().unwrap_or_default();
    Some(Row {
        value: alias.as_str().to_lowercase(),
        name: js_text::trim(name).to_owned(),
        is_variant: aliased.get(2).is_some(),
        text: parts.collect::<Vec<_>>().join(" · "),
    })
}

/// `parseModelDialog`: the plain model rows, as `Default` and the `(1M context)` variants are
/// not models of their own. Reads both the CLI's current dialog, which names each model, and the
/// older one, which led with its alias.
pub fn parse_model_dialog(screen: &str) -> Vec<ModelChoice> {
    let lines: Vec<&str> = screen.split('\n').collect();
    let Some(start) = lines.iter().rposition(|line| line.contains(TITLE)) else {
        return Vec::new();
    };
    let mut rows: Vec<Row> = Vec::new();
    // The row a wrapped description continues, as an index into `rows`.
    let mut last: Option<usize> = None;
    for line in &lines[start + 1..] {
        if let Some(found) = ROW.captures(line) {
            last = row_of(found.get(1).map_or("", |rest| rest.as_str())).map(|row| {
                rows.push(row);
                rows.len() - 1
            });
        } else if let Some(row) = last.and_then(|index| rows.get_mut(index))
            && CONTINUATION.is_match(line)
        {
            row.text.push(' ');
            row.text.push_str(js_text::trim(line));
        } else {
            last = None;
        }
    }
    let mut seen = HashSet::new();
    rows.into_iter()
        .filter_map(|row| {
            if row.is_variant || !MODEL_NAME.is_match(&row.name) || !seen.insert(row.value.clone())
            {
                return None;
            }
            // A price there is the CLI's list price, not necessarily what this account pays.
            let description = row
                .text
                .split(" · ")
                .map(js_text::trim)
                .filter(|note| !note.is_empty() && !note.contains('$'))
                .collect::<Vec<_>>()
                .join(" · ");
            Some(ModelChoice {
                value: row.value,
                name: row.name,
                description: (!description.is_empty()).then_some(description),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn choice(value: &str, name: &str, description: Option<&str>) -> ModelChoice {
        ModelChoice {
            value: value.into(),
            name: name.into(),
            description: description.map(String::from),
        }
    }

    const SCREEN: &str = "❯ /model

 Select model
 Switch between Claude models. Your pick becomes the default for new sessions. For other/previous model names,
 specify with --model.

 ❯ 1. Default (recommended) ✔  Use the default model (currently Opus 5.5) · $4/$20 per Mtok
   2. Opus                     Opus 5.5 · Best for everyday, complex tasks · $4/$20 per Mtok
   3. Fable                    Fable 5.1 · Most capable for your hardest and longest-running tasks
   4. Sonnet                   Sonnet 5.5 · Efficient for routine tasks · $2/$10 per Mtok
   5. Haiku                    Haiku 5.5 · Fastest for quick answers · $0.10/$0.50 per Mtok ($0.50/$2.50 for
                               prompts over 100k)

   ◉ xHigh effort ←/→ to adjust

 Enter to set as default · s to set this session only · Esc to cancel";

    #[test]
    fn tells_a_drawn_dialog_from_its_title_left_above_a_closed_one() {
        assert!(is_drawn(SCREEN));
        assert!(is_drawn(&format!("{SCREEN}\n\n")));
        let closed = " Select model\n  ⎿  Kept model as Opus 5.5 (default)\n\n╭───╮\n│ > │\n╰───╯";
        assert!(is_open(closed));
        assert!(!is_drawn(closed));
        assert!(!is_drawn(" Esc to cancel"));
    }

    /// X8DD9AT2: 2.1.341 ends the dialog `s to use this session only · enter to save · esc to
    /// cancel`. No screen of it was recorded: this one is put together from the feedback's words
    /// and the rows of the dialog before it, the cursor on the model in use.
    const LOWER_CASE_SCREEN: &str = "❯ /model

 Select model
 Switch between Claude models. Your pick becomes the default for new sessions. For
 other/previous model names, specify with --model.

   1. Default (recommended)    Opus 5.5 · Best for everyday, complex tasks
   2. Opus 5.5                 For complex work and everyday tasks
 ❯ 3. Sonnet 5.5 ✔             Most efficient for simpler tasks
   4. Fable 5.2                For your toughest challenges
   5. Haiku 5.5                Fastest for quick answers · $0.10/$0.50 per Mtok

 ◐ Medium effort (default) ←/→ to adjust

 s to use this session only · enter to save · esc to cancel";

    /// X8DD9AT2.
    #[test]
    fn tells_a_drawn_dialog_by_its_footer_in_either_case() {
        assert!(is_drawn(SCREEN), "until 2.1.340");
        assert!(is_drawn(LOWER_CASE_SCREEN), "since 2.1.341");
        assert!(is_drawn(&format!("{LOWER_CASE_SCREEN}\n\n")));
        let closed = " Select model\n  ⎿  Kept model as Sonnet 5.5\n\n╭───╮\n│ > │\n╰───╯";
        assert!(!is_drawn(closed));
        assert!(!is_drawn(" esc to cancel"), "no title");
        assert_eq!(
            parse_model_dialog(LOWER_CASE_SCREEN),
            [
                choice(
                    "opus",
                    "Opus 5.5",
                    Some("For complex work and everyday tasks")
                ),
                choice(
                    "sonnet",
                    "Sonnet 5.5",
                    Some("Most efficient for simpler tasks")
                ),
                choice("fable", "Fable 5.2", Some("For your toughest challenges")),
                choice("haiku", "Haiku 5.5", Some("Fastest for quick answers")),
            ]
        );
    }

    #[test]
    fn reads_the_models_their_versions_and_what_they_are_for_without_prices() {
        assert_eq!(
            parse_model_dialog(SCREEN),
            [
                choice("opus", "Opus 5.5", Some("Best for everyday, complex tasks")),
                choice(
                    "fable",
                    "Fable 5.1",
                    Some("Most capable for your hardest and longest-running tasks")
                ),
                choice("sonnet", "Sonnet 5.5", Some("Efficient for routine tasks")),
                choice("haiku", "Haiku 5.5", Some("Fastest for quick answers")),
            ]
        );
    }

    #[test]
    fn reads_the_dialog_of_newer_clis_which_names_each_model_and_leaves_out_its_alias() {
        let screen = [
            " Select model",
            " Switch between Claude models. Your pick becomes the default for new sessions. For",
            " other/previous model names, specify with --model.",
            "",
            " ❯ 1. Default (recommended) ✔  Opus 5.5 · Best for everyday, complex tasks",
            "   2. Opus 5.5                 For complex work and everyday tasks",
            "   3. Sonnet 5.5               Most efficient for simpler tasks",
            "   4. Fable 5.2                For your toughest challenges",
            "   5. Haiku 5.5                Fastest for quick answers · $0.10/$0.50 per Mtok",
            "   ▸  More models",
            "",
            " ◐ Medium effort (default) ←/→ to adjust",
            "",
            " Enter to set as default · s to use this session only · Esc to cancel",
        ]
        .join("\n");
        assert_eq!(
            parse_model_dialog(&screen),
            [
                choice(
                    "opus",
                    "Opus 5.5",
                    Some("For complex work and everyday tasks")
                ),
                choice(
                    "sonnet",
                    "Sonnet 5.5",
                    Some("Most efficient for simpler tasks")
                ),
                choice("fable", "Fable 5.2", Some("For your toughest challenges")),
                choice("haiku", "Haiku 5.5", Some("Fastest for quick answers")),
            ]
        );
    }

    #[test]
    fn keeps_the_first_row_of_a_family_a_selected_row_and_one_without_a_description() {
        let screen = [
            "Select model",
            " ❯ 2. Opus 5.5 ✔  Best",
            "   3. Opus 5 (1M context)   Long",
            "   4. Opus 5      Older",
            "   5. Haiku 5.5",
            "      ▸ wrapped notes do not join a row that ended",
        ]
        .join("\n");
        assert_eq!(
            parse_model_dialog(&screen),
            [
                choice("opus", "Opus 5.5", Some("Best")),
                choice("haiku", "Haiku 5.5", None),
            ]
        );
    }

    #[test]
    fn copes_with_the_selected_row_a_check_mark_and_tight_columns() {
        let screen = "Select model\n ❯ 2. Haiku ✔ Haiku 5.5 · Fast\n   3. Opus Opus 5.5";
        assert_eq!(
            parse_model_dialog(screen),
            [
                choice("haiku", "Haiku 5.5", Some("Fast")),
                choice("opus", "Opus 5.5", None),
            ]
        );
    }

    #[test]
    fn joins_a_description_the_terminal_wrapped() {
        let screen = [
            "Select model",
            "   3. Fable    Fable 5.1 · Most capable for your hardest",
            "               and longest-running tasks",
            "  ◉ xHigh effort",
        ]
        .join("\n");
        assert_eq!(
            parse_model_dialog(&screen)[0].description.as_deref(),
            Some("Most capable for your hardest and longest-running tasks")
        );
    }

    #[test]
    fn leaves_out_variants_that_are_not_models_of_their_own() {
        let screen =
            "Select model\n  2. Opus (1M context)   Opus 5.5 · Long\n  3. Opus   Opus 5.5 · Best";
        let descriptions: Vec<_> = parse_model_dialog(screen)
            .into_iter()
            .map(|row| row.description)
            .collect();
        assert_eq!(descriptions, [Some("Best".to_owned())]);
    }

    #[test]
    fn finds_nothing_where_there_is_no_dialog_or_a_changed_one() {
        assert_eq!(parse_model_dialog("❯ \n  1. Opus  Opus 5.5"), []);
        assert_eq!(
            parse_model_dialog("Select model\n  whatever this became"),
            []
        );
    }

    // readModelChoices: Esc only once the dialog is open.
    #[test]
    fn tells_an_open_dialog_from_any_other_tail() {
        assert!(is_open(SCREEN));
        assert!(!is_open(""));
        assert!(!is_open("❯ /model"));
    }
}
