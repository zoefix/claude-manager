//! What `/review` looks at, in the person's words and in the server's.

use serde_json::{Value, json};

/// A commit is named by at least so many digits, as git has it.
const MIN_COMMIT_CHARS: usize = 4;
const MAX_COMMIT_CHARS: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::codex) enum Target {
    /// Whatever is not committed yet.
    Uncommitted,
    /// What the branch the folder is on has that this one has not.
    Branch(String),
    Commit {
        sha: String,
        title: Option<String>,
    },
    /// The person's own words to the reviewer.
    Custom(String),
}

impl Target {
    /// What follows `/review`: nothing, `branch main`, `commit 1234567`, or words of any kind.
    pub(super) fn read(words: &str) -> Self {
        let mut parts = words.split_whitespace();
        match (parts.next(), parts.next(), parts.next()) {
            (None, ..) => Self::Uncommitted,
            (Some("branch"), Some(branch), None) => Self::Branch(branch.to_owned()),
            (Some("commit"), Some(sha), rest) if is_commit(sha) => Self::Commit {
                sha: sha.to_owned(),
                title: rest.map(|_| {
                    let (_, rest) = words.split_once(sha).unwrap_or_default();
                    rest.trim().to_owned()
                }),
            },
            _ => Self::Custom(words.trim().to_owned()),
        }
    }

    /// `target` of `review/start`.
    pub(in crate::codex) fn official(&self) -> Value {
        match self {
            Self::Uncommitted => json!({ "type": "uncommittedChanges" }),
            Self::Branch(branch) => json!({ "type": "baseBranch", "branch": branch }),
            Self::Commit { sha, title } => {
                json!({ "type": "commit", "sha": sha, "title": title })
            }
            Self::Custom(words) => json!({ "type": "custom", "instructions": words }),
        }
    }
}

fn is_commit(word: &str) -> bool {
    let is_named = (MIN_COMMIT_CHARS..=MAX_COMMIT_CHARS).contains(&word.len());
    is_named && word.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// The command a review was asked for with, by what the server `told` the reviewer: that is all it
/// keeps of it, as a message of the person's. None for a message that is no such thing: words of
/// one's own are, where they stand in a review.
pub(in crate::codex) fn typed(told: &str, is_in_review: bool) -> Option<String> {
    let target = target_of(told).or_else(|| is_in_review.then(|| told.trim().to_owned()))?;
    Some(format!("/review {target}").trim_end().to_owned())
}

/// What the server's own words to a reviewer name; none for the person's.
fn target_of(told: &str) -> Option<String> {
    let current = "Review the current code changes (staged, unstaged, and untracked files) and \
                   provide prioritized findings.";
    if told == current {
        return Some(String::new());
    }
    let asked = told.strip_suffix(" Provide prioritized, actionable findings.")?;
    if let Some(branch) = asked.strip_prefix("Review the code changes against the base branch '") {
        let (branch, _) = branch.split_once("'. ")?;
        return Some(format!("branch {branch}"));
    }
    let commit = asked.strip_prefix("Review the code changes introduced by commit ")?;
    let commit = commit.strip_suffix('.')?;
    // `1234567 ("Its title")`.
    let named = commit.split_once(" (\"").and_then(|(sha, title)| {
        let title = title.strip_suffix("\")")?;
        Some(format!("commit {sha} {title}"))
    });
    Some(named.unwrap_or_else(|| format!("commit {commit}")))
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    fn commit(sha: &str, title: Option<&str>) -> Target {
        Target::Commit {
            sha: sha.to_owned(),
            title: title.map(str::to_owned),
        }
    }

    #[test]
    fn reads_what_is_to_be_reviewed() {
        for (words, target) in [
            ("", Target::Uncommitted),
            (" ", Target::Uncommitted),
            ("branch main", Target::Branch("main".to_owned())),
            (
                "branch  feat/sign-in ",
                Target::Branch("feat/sign-in".to_owned()),
            ),
            ("commit 1234567", commit("1234567", None)),
            (
                "commit d6b9073367cd  Add the form",
                commit("d6b9073367cd", Some("Add the form")),
            ),
        ] {
            assert_eq!(Target::read(words), target, "{words}");
        }
        for words in [
            "look only at the names",
            "branch",
            "branch main but only its tests",
            "commit",
            "commit the-last-one",
            "commit abc",
            "commits 1234567",
        ] {
            let custom = Target::Custom(words.to_owned());
            assert_eq!(Target::read(words), custom, "{words}");
        }
    }

    #[test]
    fn asks_in_the_servers_words() {
        for (words, official) in [
            ("", json!({ "type": "uncommittedChanges" })),
            (
                "branch main",
                json!({ "type": "baseBranch", "branch": "main" }),
            ),
            (
                "commit 1234567",
                json!({ "type": "commit", "sha": "1234567", "title": null }),
            ),
            (
                "commit 1234567 Add it",
                json!({ "type": "commit", "sha": "1234567", "title": "Add it" }),
            ),
            (
                "look for races",
                json!({ "type": "custom", "instructions": "look for races" }),
            ),
        ] {
            assert_eq!(Target::read(words).official(), official, "{words}");
        }
    }

    /// As the server words them.
    #[test]
    fn finds_the_command_in_what_a_reviewer_was_told() {
        for (told, command) in [
            (
                "Review the current code changes (staged, unstaged, and untracked files) and \
                 provide prioritized findings.",
                "/review",
            ),
            (
                "Review the code changes against the base branch 'main'. The merge base commit \
                 for this comparison is 1234567. Run `git diff 1234567` to inspect the changes \
                 relative to main. Provide prioritized, actionable findings.",
                "/review branch main",
            ),
            (
                "Review the code changes introduced by commit 1234567. Provide prioritized, \
                 actionable findings.",
                "/review commit 1234567",
            ),
            (
                "Review the code changes introduced by commit 1234567 (\"Add (it)\"). Provide \
                 prioritized, actionable findings.",
                "/review commit 1234567 Add (it)",
            ),
        ] {
            for is_in_review in [true, false] {
                assert_eq!(typed(told, is_in_review).as_deref(), Some(command));
            }
            let words = command.strip_prefix("/review").unwrap_or_default();
            assert!(!matches!(Target::read(words), Target::Custom(_)), "{words}");
        }
    }

    #[test]
    fn words_of_ones_own_are_a_command_only_in_a_review() {
        for words in [
            "look for races",
            "Review the current code changes and provide prioritized findings.",
            "Provide prioritized, actionable findings.",
            "Look for races. Provide prioritized, actionable findings.",
            "Review the code changes against the base branch 'main'. Quickly.",
        ] {
            assert_eq!(typed(words, false), None, "{words}");
            let command = format!("/review {words}");
            assert_eq!(typed(words, true), Some(command));
        }
    }
}
