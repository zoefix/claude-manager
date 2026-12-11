//! A `read` rule: members read the files of one folder without asking, with programs that only
//! read, or copy them into the task's own folder. Only options known to read are let through,
//! never one that follows links out of the folder, and every path read is a whole one that lies
//! in it once its links are resolved: the folder a member's shell is in cannot change it.

use std::path::{Path, PathBuf};

use super::shell;
use crate::crew::waits::paths;

/// A program that only reads what it is given.
struct Reader {
    name: &'static str,
    /// Options of one letter it may have, alone or together: `-la`.
    letters: &'static str,
    /// Options that take a number, as `-n 5` or `-n5`.
    numbered: &'static str,
    /// Its first word that is not an option is a pattern, not a path.
    has_pattern: bool,
}

const fn reader(name: &'static str, letters: &'static str, numbered: &'static str) -> Reader {
    Reader {
        name,
        letters,
        numbered,
        has_pattern: false,
    }
}

const fn searcher(name: &'static str, letters: &'static str) -> Reader {
    Reader {
        name,
        letters,
        numbered: "ABCm",
        has_pattern: true,
    }
}

/// None of them follows a link inside a folder, as `-L` or `-R` would.
const READERS: [Reader; 21] = [
    reader("cat", "nbsvetu", ""),
    reader("head", "qv", "nc"),
    reader("tail", "qv", "nc"),
    reader("wc", "clmwL", ""),
    reader("ls", "1aAlhrtSdFGinpR", ""),
    reader("stat", "", ""),
    reader("file", "bhiz", ""),
    reader("du", "shacdkx", "d"),
    reader("md5sum", "bt", ""),
    reader("sha1sum", "bt", ""),
    reader("sha256sum", "bt", ""),
    reader("sha512sum", "bt", ""),
    reader("shasum", "bt", "a"),
    reader("md5", "qr", ""),
    reader("cksum", "", ""),
    reader("tree", "adfhspDFC", "L"),
    reader("diff", "uqNwbiBEac", "U"),
    reader("cmp", "lsb", ""),
    searcher("grep", "inrlLcvwxhHoEFsqI"),
    searcher("egrep", "inrlLcvwxhHoEFsqI"),
    searcher("rg", "inlcvwxSsFHNuoqI"),
];

/// Options `cp` may have: none follows a link or asks.
const COPY_LETTERS: &str = "aprRvnf";

/// Whether `command` only reads files of `root`, or copies them into `base`. Blocking.
pub(super) fn covers(root: &Path, command: &str, base: &Path) -> bool {
    let Some(words) = shell::plain_words(command) else {
        return false;
    };
    let Some((program, rest)) = words.split_first() else {
        return false;
    };
    let Some(real_root) = root.canonicalize().ok().filter(|real| real == root) else {
        return false;
    };
    if *program == "cp" {
        return copies(&real_root, rest, base);
    }
    let Some(reader) = READERS.iter().find(|reader| reader.name == *program) else {
        return false;
    };
    let Some(mut named) = operands(rest, reader.letters, reader.numbered) else {
        return false;
    };
    if reader.has_pattern {
        if named.is_empty() {
            return false;
        }
        named.remove(0);
    }
    !named.is_empty() && named.iter().all(|path| inside(path, base, &real_root))
}

/// `cp` of files in `root` to a place in the task's own folder that is not in `root`.
fn copies(root: &Path, words: &[&str], base: &Path) -> bool {
    let Some(named) = operands(words, COPY_LETTERS, "") else {
        return false;
    };
    let Some((target, sources)) = named.split_last() else {
        return false;
    };
    let Some(real_base) = base.canonicalize().ok() else {
        return false;
    };
    let into_own = resolved(target, base)
        .is_some_and(|target| target.starts_with(&real_base) && !target.starts_with(root));
    !sources.is_empty() && into_own && sources.iter().all(|path| inside(path, base, root))
}

/// The words that are not options, when every option is one the program may have.
fn operands<'a>(words: &[&'a str], letters: &str, numbered: &str) -> Option<Vec<&'a str>> {
    let mut named = Vec::new();
    let mut rest = words.iter();
    let mut is_after_options = false;
    while let Some(word) = rest.next() {
        if is_after_options || !word.starts_with('-') || *word == "-" {
            named.push(*word);
            continue;
        }
        if *word == "--" {
            is_after_options = true;
            continue;
        }
        let options = word.strip_prefix('-')?;
        if options.starts_with('-') {
            return None;
        }
        for (at, letter) in options.char_indices() {
            if numbered.contains(letter) {
                let number = &options[at + letter.len_utf8()..];
                let number = if number.is_empty() {
                    *rest.next()?
                } else {
                    number
                };
                if number.is_empty() || !number.bytes().all(|byte| byte.is_ascii_digit()) {
                    return None;
                }
                break;
            }
            if !letters.contains(letter) {
                return None;
            }
        }
    }
    Some(named)
}

/// `named` from `base`, with the links of what there is of it followed.
fn resolved(named: &str, base: &Path) -> Option<PathBuf> {
    if named == "-" {
        return None;
    }
    let path = paths::absolute(named, base).ok()?;
    paths::real(&path)
}

fn inside(named: &str, base: &Path, root: &Path) -> bool {
    Path::new(named).is_absolute()
        && resolved(named, base).is_some_and(|path| path.starts_with(root))
}

#[cfg(test)]
#[path = "read_rule_tests.rs"]
mod tests;
