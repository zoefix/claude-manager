//! Path prefixes of task scopes: how they are kept, when two overlap, which changed files they
//! leave out, and which paths a line of git's numstat names.

/// A scope entry as it is kept: relative to the repository, `/` between its parts, without
/// `./`, a trailing `/` or a trailing `/**`. `roots` are the goal's folders, which a path given
/// in full starts with. `Err` says what to write instead.
pub(in crate::crew) fn prefix(said: &str, roots: &[String]) -> Result<String, &'static str> {
    let said = said.trim().replace('\\', "/");
    let mut path = said.as_str();
    if path.starts_with('/') {
        let root = roots
            .iter()
            .map(|root| root.trim_end_matches('/'))
            .filter(|root| !root.is_empty() && is_within(path.trim_end_matches('/'), root))
            .max_by_key(|root| root.len())
            .ok_or("give paths relative to the repository")?;
        path = &path[root.len()..];
    }
    while let Some(rest) = ["/**", "/*", "/"]
        .iter()
        .find_map(|tail| path.strip_suffix(tail))
    {
        path = rest;
    }
    let parts: Vec<&str> = path
        .split('/')
        .filter(|part| !part.is_empty() && *part != ".")
        .collect();
    if parts.is_empty() {
        return Err("name the folders or files it changes, not the whole repository");
    }
    if parts.contains(&"..") {
        return Err("a path may not step out of the repository");
    }
    if parts.iter().any(|part| part.contains(['*', '?'])) {
        return Err("give path prefixes, not patterns");
    }
    Ok(parts.join("/"))
}

/// Whether `path` is `prefix` or lies in it.
pub(in crate::crew) fn is_within(path: &str, prefix: &str) -> bool {
    path.strip_prefix(prefix)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// Whether work in one scope may touch what the other covers.
pub(super) fn overlap(left: &[String], right: &[String]) -> bool {
    left.iter().any(|one| {
        right
            .iter()
            .any(|other| is_within(one, other) || is_within(other, one))
    })
}

/// Those of `paths` that no prefix of `scope` covers; none for a task without a scope.
pub(super) fn outside<'a>(
    paths: impl IntoIterator<Item = &'a String>,
    scope: &[String],
) -> Vec<String> {
    if scope.is_empty() {
        return Vec::new();
    }
    paths
        .into_iter()
        .filter(|path| !scope.iter().any(|prefix| is_within(path, prefix)))
        .cloned()
        .collect()
}

/// The paths one line of `git diff --numstat` names: both sides of a rename (`a => b`,
/// `dir/{a => b}/file`), without git's quoting.
pub(in crate::crew) fn named(said: &str) -> Vec<String> {
    const ARROW: &str = " => ";
    let Some(arrow) = said.find(ARROW) else {
        return vec![unquoted(said)];
    };
    let after = arrow + ARROW.len();
    let braces = said[..arrow]
        .rfind('{')
        .zip(said[after..].find('}').map(|close| after + close));
    let Some((open, close)) = braces else {
        return vec![unquoted(&said[..arrow]), unquoted(&said[after..])];
    };
    let (head, tail) = (&said[..open], &said[close + 1..]);
    [&said[open + 1..arrow], &said[after..close]]
        .iter()
        .map(|middle| {
            let whole = format!("{head}{middle}{tail}");
            let parts: Vec<&str> = whole.split('/').filter(|part| !part.is_empty()).collect();
            parts.join("/")
        })
        .collect()
}

/// A path as git wrote it: quoted names carry C escapes, with other bytes in octal.
fn unquoted(said: &str) -> String {
    let Some(inner) = said
        .strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'))
    else {
        return said.to_owned();
    };
    let mut bytes = Vec::with_capacity(inner.len());
    let mut rest = inner.bytes().peekable();
    while let Some(byte) = rest.next() {
        if byte != b'\\' {
            bytes.push(byte);
            continue;
        }
        match rest.next() {
            Some(b't') => bytes.push(b'\t'),
            Some(b'n') => bytes.push(b'\n'),
            Some(b'r') => bytes.push(b'\r'),
            Some(first @ b'0'..=b'7') => {
                let mut value = u32::from(first - b'0');
                for _ in 0..2 {
                    match rest.next_if(|next| (b'0'..=b'7').contains(next)) {
                        Some(next) => value = value * 8 + u32::from(next - b'0'),
                        None => break,
                    }
                }
                bytes.push(u8::try_from(value).unwrap_or(b'?'));
            }
            Some(other) => bytes.push(other),
            None => bytes.push(b'\\'),
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    fn scope(entries: &[&str]) -> Vec<String> {
        entries.iter().map(|entry| (*entry).to_owned()).collect()
    }

    #[test]
    fn a_scope_entry_is_kept_relative_and_plain() {
        let roots = scope(&["/work/app", "/work/app/.claude/worktrees/cm-goal-o1"]);
        for (said, kept) in [
            ("src/api", "src/api"),
            (" ./src//api/ ", "src/api"),
            ("src/api/**", "src/api"),
            ("src\\api\\*", "src/api"),
            ("/work/app/src/a.rs", "src/a.rs"),
            ("/work/app/.claude/worktrees/cm-goal-o1/docs/", "docs"),
            ("app/[id]/page.tsx", "app/[id]/page.tsx"),
        ] {
            assert_eq!(prefix(said, &roots), Ok(kept.to_owned()), "{said}");
        }
        for said in ["", ".", "/", "/work/app", "/etc/passwd", "../x", "src/*.rs"] {
            assert!(prefix(said, &roots).is_err(), "{said}");
        }
        assert!(prefix("/work/apple/src", &roots).is_err(), "not the folder");
    }

    #[test]
    fn scopes_overlap_by_whole_parts_only() {
        let api = scope(&["src/api"]);
        assert!(overlap(&api, &scope(&["src/api/users.rs"])));
        assert!(overlap(&api, &scope(&["docs", "src"])));
        assert!(overlap(&api, &api));
        assert!(!overlap(&api, &scope(&["src/apis", "src/ui"])));
        assert!(!overlap(&api, &[]));
    }

    #[test]
    fn what_no_prefix_covers_is_outside() {
        let changed = scope(&["src/api/a.rs", "src/apis/b.rs", "Cargo.toml"]);
        let left = outside(&changed, &scope(&["src/api", "Cargo.toml"]));
        assert_eq!(left, ["src/apis/b.rs"]);
        assert!(outside(&changed, &[]).is_empty(), "no scope, no warning");
    }

    #[test]
    fn numstat_names_both_sides_of_a_rename_without_quoting() {
        assert_eq!(named("src/a.rs"), ["src/a.rs"]);
        assert_eq!(named("a.rs => b.rs"), ["a.rs", "b.rs"]);
        assert_eq!(
            named("src/{old => new}/a.rs"),
            ["src/old/a.rs", "src/new/a.rs"]
        );
        assert_eq!(named("src/{ => sub}/a.rs"), ["src/a.rs", "src/sub/a.rs"]);
        assert_eq!(named("{lib => src}/a.rs"), ["lib/a.rs", "src/a.rs"]);
        assert_eq!(named("\"docs/\\344\\270\\255.md\""), ["docs/中.md"]);
        assert_eq!(named("\"a\\tb\" => c"), ["a\tb", "c"]);
        assert_eq!(named("{x}.rs"), ["{x}.rs"]);
    }
}
