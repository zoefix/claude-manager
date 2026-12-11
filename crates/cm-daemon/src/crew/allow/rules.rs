//! A goal's rules: what each lets members run without asking, checked as 駕駛員 proposes it and
//! again for every command. Whatever a rule does not plainly cover is asked about.

use std::path::{Path, PathBuf};

use cm_proto::{ApiError, CrewRuleKind, MAX_CREW_FOLDER_CHARS, MAX_CREW_RULE_CHARS};

use super::{read_rule, shell};
use crate::crew::directory::validate::invalid;
use crate::crew::waits::paths;

const FIELD: &str = "rule";

/// A rule as 駕駛員 writes it: `exact:`, `prefix:`, `read:` or `tool:`, then its value.
pub(super) fn parse(text: &str) -> Result<(CrewRuleKind, &str), ApiError> {
    let (kind, value) = text.split_once(':').ok_or_else(|| {
        invalid(
            FIELD,
            "invalid",
            "a rule is exact:, prefix:, read: or tool:, then the command, its start, the folder \
             or the program",
        )
    })?;
    let kind = match kind.trim() {
        "exact" => CrewRuleKind::Exact,
        "prefix" => CrewRuleKind::Prefix,
        "read" => CrewRuleKind::Read,
        "tool" => CrewRuleKind::Tool,
        other => {
            return Err(invalid(
                FIELD,
                "invalid",
                format!("{other} is no kind of rule: exact, prefix, read or tool"),
            ));
        }
    };
    Ok((kind, value.trim()))
}

pub(super) fn word(kind: CrewRuleKind) -> &'static str {
    match kind {
        CrewRuleKind::Exact => "exact",
        CrewRuleKind::Prefix => "prefix",
        CrewRuleKind::Read => "read",
        CrewRuleKind::Tool => "tool",
    }
}

pub(super) fn kind_of(word: &str) -> Option<CrewRuleKind> {
    match word {
        "exact" => Some(CrewRuleKind::Exact),
        "prefix" => Some(CrewRuleKind::Prefix),
        "read" => Some(CrewRuleKind::Read),
        "tool" => Some(CrewRuleKind::Tool),
        _ => None,
    }
}

/// An `exact` or `prefix` rule's command, as it is kept.
pub(super) fn checked_command(kind: CrewRuleKind, value: &str) -> Result<String, ApiError> {
    let command = crate::crew::tools::member::checked_command(value)?;
    if command.chars().count() > MAX_CREW_RULE_CHARS {
        return Err(invalid(
            FIELD,
            "too_long",
            format!("a rule is at most {MAX_CREW_RULE_CHARS} characters"),
        ));
    }
    if shell::runs_script(&command) {
        return Err(invalid(
            FIELD,
            "script",
            "it runs a script of the project: approve it with always instead, which holds in \
             the goal while the script stays the same",
        ));
    }
    if kind == CrewRuleKind::Prefix {
        let words = shell::plain_words(&command).ok_or_else(|| {
            invalid(
                FIELD,
                "shell",
                "a prefix is plain words: no ; | & $ ( ) < > backquote, quote, escape, pattern \
                 or new line",
            )
        })?;
        if words.first().is_some_and(|first| shell::is_runner(first)) {
            return Err(invalid(
                FIELD,
                "runner",
                "a prefix may not start with a shell, an interpreter or a program that runs \
                 others: anything could follow it",
            ));
        }
    }
    Ok(command)
}

/// A `tool` rule's program: a whole path to a file there is, its links resolved, which is not a
/// shell or an interpreter and is not in the goal's own folders, where members change files.
/// Blocking.
pub(super) fn checked_tool(value: &str, own: &[PathBuf]) -> Result<String, ApiError> {
    let shown = crate::team::stream::clean(value, MAX_CREW_FOLDER_CHARS);
    let refused = |reason: &str, why: &str| invalid(FIELD, reason, format!("{shown}: {why}"));
    let path = Path::new(value);
    if value.chars().count() > MAX_CREW_FOLDER_CHARS || value.contains('\0') {
        return Err(refused("invalid", "not a path"));
    }
    if !path.is_absolute()
        || path
            .components()
            .any(|part| part == std::path::Component::ParentDir)
    {
        return Err(refused(
            "relative",
            "give the program's whole path, from the root, without ..",
        ));
    }
    let real = path
        .canonicalize()
        .ok()
        .filter(|real| real.is_file())
        .ok_or_else(|| refused("missing", "there is no such program"))?;
    if shell::is_runner(value) || real.to_str().is_none_or(shell::is_runner) {
        return Err(refused(
            "runner",
            "a shell, an interpreter or a program that runs others could run anything",
        ));
    }
    let is_own = own
        .iter()
        .filter_map(|folder| folder.canonicalize().ok())
        .any(|folder| real.starts_with(folder));
    if is_own {
        return Err(refused(
            "inside",
            "members change the files of the goal's own folders: approve it with always instead",
        ));
    }
    Ok(real.display().to_string())
}

/// What a command is checked against a rule with.
pub(super) struct Context<'a> {
    /// The task's own folder, which relative paths are from.
    pub(super) base: &'a Path,
}

/// Whether the rule plainly covers `command`. Blocking: paths are resolved.
pub(super) fn covers(kind: CrewRuleKind, value: &str, command: &str, context: &Context) -> bool {
    let command = command.trim();
    if shell::runs_script(command) {
        return false;
    }
    match kind {
        CrewRuleKind::Exact => command == value,
        CrewRuleKind::Prefix => {
            !shell::has_syntax(command)
                && command
                    .strip_prefix(value)
                    .is_some_and(|rest| rest.is_empty() || rest.starts_with(char::is_whitespace))
        }
        CrewRuleKind::Read => read_rule::covers(Path::new(value), command, context.base),
        CrewRuleKind::Tool => runs_tool(Path::new(value), command, context.base),
    }
}

/// `command` runs the program at `tool` by its whole path, with plain words.
fn runs_tool(tool: &Path, command: &str, base: &Path) -> bool {
    let Some(words) = shell::plain_words(command) else {
        return false;
    };
    let Some(first) = words.first() else {
        return false;
    };
    if !first.starts_with('/') {
        return false;
    }
    paths::absolute(first, base)
        .ok()
        .and_then(|path| path.canonicalize().ok())
        .is_some_and(|real| real == tool)
}

#[cfg(test)]
#[path = "rules_tests.rs"]
mod tests;
