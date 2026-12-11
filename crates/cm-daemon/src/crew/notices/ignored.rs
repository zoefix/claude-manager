//! Files that never count as a task's change on the board: lock files and what programs
//! generate ([`DEFAULT_CREW_BOARD_IGNORED`]), and the project's own (`boardIgnored`).
//!
//! An entry without `/` is a name: any file or folder of that name, at any depth. One with `/`
//! is a path relative to the repository: that file, or everything in that folder. `*` stands
//! for any run of characters within one part, `?` for one.

use std::collections::BTreeSet;

use cm_proto::DEFAULT_CREW_BOARD_IGNORED;

#[derive(Debug, Clone)]
pub(in crate::crew) struct Ignored {
    names: Vec<String>,
    paths: Vec<Vec<String>>,
}

impl Ignored {
    /// The usual ones and the project's.
    pub(in crate::crew) fn new(project: &[String]) -> Self {
        let mut ignored = Self {
            names: Vec::new(),
            paths: Vec::new(),
        };
        let entries = DEFAULT_CREW_BOARD_IGNORED
            .iter()
            .copied()
            .chain(project.iter().map(String::as_str));
        for entry in entries {
            let parts = parts(entry);
            match parts.as_slice() {
                [] => {}
                [name] if !entry.trim().trim_start_matches("./").contains(['/', '\\']) => {
                    ignored.names.push(name.clone());
                }
                _ => ignored.paths.push(parts),
            }
        }
        ignored
    }

    pub(in crate::crew) fn is_ignored(&self, path: &str) -> bool {
        let parts = parts(path);
        let has_name = parts
            .iter()
            .any(|part| self.names.iter().any(|name| matches(name, part)));
        has_name
            || self.paths.iter().any(|entry| {
                entry.len() <= parts.len()
                    && entry
                        .iter()
                        .zip(&parts)
                        .all(|(pattern, part)| matches(pattern, part))
            })
    }

    /// Those of `paths` that count, once each, in order.
    pub(in crate::crew) fn counted<I, S>(&self, paths: I) -> BTreeSet<String>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        paths
            .into_iter()
            .filter(|path| !self.is_ignored(path.as_ref()))
            .map(|path| path.as_ref().to_owned())
            .collect()
    }
}

/// A path's parts, without `.`, empty parts or a trailing `/`.
fn parts(path: &str) -> Vec<String> {
    path.trim()
        .split(['/', '\\'])
        .filter(|part| !part.is_empty() && *part != ".")
        .map(str::to_owned)
        .collect()
}

/// Whether `text` is what `pattern` says, `*` and `?` as wildcards.
fn matches(pattern: &str, text: &str) -> bool {
    let (pattern, text): (Vec<char>, Vec<char>) =
        (pattern.chars().collect(), text.chars().collect());
    let (mut at, mut read) = (0, 0);
    // Where the last `*` was, and where the text was when it was met.
    let mut star: Option<(usize, usize)> = None;
    while read < text.len() {
        match pattern.get(at) {
            Some('*') => {
                star = Some((at, read));
                at += 1;
            }
            Some(&wanted) if wanted == '?' || wanted == text[read] => {
                at += 1;
                read += 1;
            }
            _ => match star {
                Some((was, from)) => {
                    at = was + 1;
                    read = from + 1;
                    star = Some((was, from + 1));
                }
                None => return false,
            },
        }
    }
    pattern[at..].iter().all(|left| *left == '*')
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    #[test]
    fn lock_files_count_nowhere_in_the_repository() {
        let ignored = Ignored::new(&[]);
        for path in ["Cargo.lock", "crates/app/Cargo.lock", "web/pnpm-lock.yaml"] {
            assert!(ignored.is_ignored(path), "{path}");
        }
        for path in ["src/lock.rs", "Cargo.toml", "Cargo.lock.md"] {
            assert!(!ignored.is_ignored(path), "{path}");
        }
    }

    #[test]
    fn the_project_adds_names_folders_and_patterns() {
        let project = [
            "dist".to_owned(),
            "src/gen/".to_owned(),
            "*.pb.go".to_owned(),
        ];
        let ignored = Ignored::new(&project);
        for path in [
            "dist/app.js",
            "web/dist/app.js",
            "src/gen/api.ts",
            "src/gen",
            "proto/user.pb.go",
        ] {
            assert!(ignored.is_ignored(path), "{path}");
        }
        for path in [
            "src/generate.rs",
            "lib/src/gen/api.ts",
            "user.go",
            "distant.rs",
        ] {
            assert!(!ignored.is_ignored(path), "{path}");
        }
    }

    #[test]
    fn patterns_match_within_one_part() {
        assert!(matches("*.lock", "yarn.lock"));
        assert!(matches("a?c", "abc"));
        assert!(matches("*a*b*", "xxaxxbxx"));
        assert!(!matches("*.lock", "yarn.locks"));
        assert!(!matches("a?c", "ac"));
        let ignored = Ignored::new(&["src/*/gen".to_owned()]);
        assert!(ignored.is_ignored("src/api/gen/a.ts"));
        assert!(!ignored.is_ignored("src/api/sub/gen/a.ts"));
    }

    #[test]
    fn what_counts_keeps_each_path_once() {
        let ignored = Ignored::new(&[]);
        let counted = ignored.counted(["b.rs", "Cargo.lock", "a.rs", "b.rs"]);
        assert_eq!(counted.into_iter().collect::<Vec<_>>(), ["a.rs", "b.rs"]);
    }
}
