//! Words of 協作 on their way to a phone. A place on this computer is written as a person would
//! say it: what is in a task's worktree by its path in the repository, what is in a project's
//! folder from that folder's name on, the home folder as `~`. What a program or a provider said
//! (an error, why a worktree stays) loses every other path, address and link's details too, and
//! each line that looks like it holds a key, token or password, a private key's every line.
//! Words are cut on a character boundary.

use std::borrow::Cow;
use std::path::Path;

use cm_chat_proto::limits::{cut_bytes, cut_chars};
use cm_remote::api::{CrewText, mask_email};

use crate::teams::secrets::marked;

/// A longer word of a program's is none to read.
const MAX_WORD_BYTES: usize = 1024;

/// Places of this computer, and how a phone reads each.
#[derive(Debug, Clone, Default)]
pub(crate) struct Places {
    /// Longest first.
    places: Vec<(String, String)>,
}

impl Places {
    pub(crate) fn home(home: &Path) -> Self {
        let mut places = Self::default();
        places.add(&home.to_string_lossy(), "~");
        places
    }

    /// A project's folder reads from its own name on.
    pub(crate) fn and_folder(mut self, path: &str) -> Self {
        let name = crate::remote::api::machine::folder_name(path);
        self.add(path, &name);
        self
    }

    /// What is in a worktree reads as it does in the repository.
    pub(crate) fn and_worktree(mut self, path: Option<&str>) -> Self {
        if let Some(path) = path {
            self.add(path, ".");
        }
        self
    }

    fn add(&mut self, path: &str, shown: &str) {
        let path = path.trim_end_matches(['/', '\\']);
        // Nothing, or a root, would be everywhere.
        if path.len() < 2 || path.ends_with(':') {
            return;
        }
        // Programs write a Windows path either way.
        for written in [path.to_owned(), path.replace('\\', "/")] {
            if self.places.iter().all(|(known, _)| *known != written) {
                self.places.push((written, shown.to_owned()));
            }
        }
        self.places
            .sort_by_key(|(path, _)| std::cmp::Reverse(path.len()));
    }

    /// `text` with the places in it as a phone reads them.
    pub(crate) fn words(&self, text: &str) -> String {
        let mut words = text.to_owned();
        for (path, shown) in &self.places {
            words = replace_place(&words, path, shown);
        }
        words
    }

    /// [`Self::words`] of at most `most` bytes.
    pub(crate) fn line(&self, text: &str, most: usize) -> String {
        cut_bytes(&self.words(text), most).to_owned()
    }

    /// [`Self::words`] of at most `most` bytes, saying how long all of it is when that is more.
    pub(crate) fn text(&self, text: &str, most: usize) -> CrewText {
        cut_text(&self.words(text), most)
    }

    /// [`Self::said`], saying how long all of it is when it is cut.
    pub(crate) fn said_text(&self, text: &str, most: usize) -> CrewText {
        cut_text(&self.output(text), most)
    }

    /// [`Self::plain`], saying how long all of it is when it is cut.
    pub(crate) fn program(&self, text: &str, most: usize) -> CrewText {
        cut_text(&self.plain_words(text), most)
    }

    /// What a program or a provider said: no path, address, link's details or key is left in it.
    pub(crate) fn plain(&self, text: &str, most: usize) -> String {
        cut_bytes(&self.plain_words(text), most).to_owned()
    }

    /// [`Self::plain`] on one line, without control, direction or zero-width characters, of at
    /// most `most` characters.
    pub(crate) fn plain_line(&self, text: &str, most: usize) -> String {
        let line = self.plain_words(text);
        let line = line.split(['\n', '\r']).next().unwrap_or_default();
        let line: String = line.chars().filter(|c| !is_unseen(*c)).collect();
        cut_chars(line.trim(), most).to_owned()
    }

    /// What a model wrote, cut to `most` bytes: places as a phone reads them, and each line that
    /// looks like it holds a key, token or password replaced with `…`.
    pub(crate) fn said(&self, text: &str, most: usize) -> String {
        cut_bytes(&self.output(text), most).to_owned()
    }

    /// What a command printed, or ran, as a tool's output reads: places as a phone reads them,
    /// and each line that looks like it holds a key, token or password left out, a private
    /// key's every line.
    pub(crate) fn output(&self, text: &str) -> String {
        let words = self.words(text);
        let mut shown = String::with_capacity(words.len());
        for (line, is_secret) in marked(words.split_inclusive('\n')) {
            if is_secret {
                shown.push_str(if line.ends_with('\n') { "…\n" } else { "…" });
            } else {
                shown.push_str(line);
            }
        }
        shown
    }

    /// [`Self::output`] of lines read together, as a hunk's: a private key's lines are left out
    /// though each comes on its own.
    pub(crate) fn output_lines(&self, lines: &[String]) -> Vec<String> {
        let words: Vec<String> = lines.iter().map(|line| self.words(line)).collect();
        marked(words.iter().map(String::as_str))
            .into_iter()
            .map(|(line, is_secret)| {
                if is_secret {
                    "…".to_owned()
                } else {
                    line.to_owned()
                }
            })
            .collect()
    }

    fn plain_words(&self, text: &str) -> String {
        let words = self.words(text);
        let mut plain = String::with_capacity(words.len());
        for (line, is_secret) in marked(words.split_inclusive('\n')) {
            if is_secret {
                plain.push_str(if line.ends_with('\n') { "…\n" } else { "…" });
            } else {
                plain_line(line, &mut plain);
            }
        }
        plain
    }
}

/// What shows as nothing, or turns the words around it.
fn is_unseen(character: char) -> bool {
    character.is_control()
        || matches!(
            u32::from(character),
            0xad | 0x61c | 0x180e | 0x200b..=0x200f | 0x202a..=0x202e | 0x2060..=0x2069 | 0xfeff
        )
}

fn cut_text(whole: &str, most: usize) -> CrewText {
    let cut = cut_bytes(whole, most);
    CrewText {
        total: (cut.len() < whole.len()).then(|| u32::try_from(whole.len()).unwrap_or(u32::MAX)),
        text: cut.to_owned(),
    }
}

fn plain_line(line: &str, plain: &mut String) {
    let mut rest = line;
    while let Some(start) = rest.find(|character: char| !is_space(character)) {
        plain.push_str(&rest[..start]);
        let word = &rest[start..];
        let end = word.find(is_space).unwrap_or(word.len());
        // What a program printed may be of any length, and looking through it takes longer.
        if end > MAX_WORD_BYTES {
            plain.push('…');
        } else {
            plain.push_str(&plain_word(&decoded(&word[..end])));
        }
        rest = &word[end..];
    }
    plain.push_str(rest);
}

/// What ends a word: spaces, and what quotes or brackets one.
fn is_space(character: char) -> bool {
    character.is_whitespace()
        || is_mark(character)
        || matches!(
            character,
            '"' | '\'' | '`' | '(' | ')' | '[' | ']' | '<' | '>' | ',' | ';'
        )
}

/// Punctuation that follows a path or an address without a space.
fn is_mark(character: char) -> bool {
    matches!(
        character,
        '，' | '。'
            | '、'
            | '：'
            | '；'
            | '！'
            | '？'
            | '（'
            | '）'
            | '「'
            | '」'
            | '『'
            | '』'
            | '【'
            | '】'
            | '《'
            | '》'
            | '〈'
            | '〉'
            | '“'
            | '”'
            | '‘'
            | '’'
    )
}

/// What may go on with a place's name, so that it is another's: `/Users/me` in `/Users/mey`.
fn goes_on(character: char) -> bool {
    character.is_alphanumeric() || matches!(character, '-' | '_')
}

fn replace_place(text: &str, path: &str, shown: &str) -> String {
    let mut replaced = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(path) {
        let after = &rest[at + path.len()..];
        replaced.push_str(&rest[..at]);
        match after.chars().next() {
            Some(next) if goes_on(next) => {
                replaced.push_str(path);
                rest = after;
            }
            // In the repository itself: no place needs naming.
            Some('/' | '\\') if shown == "." => rest = &after[1..],
            _ => {
                replaced.push_str(shown);
                rest = after;
            }
        }
    }
    replaced.push_str(rest);
    replaced
}

/// `word` with the escapes that hide a path or an address read.
fn decoded(word: &str) -> Cow<'_, str> {
    const HIDING: [(&str, char); 5] = [
        ("2f", '/'),
        ("5c", '\\'),
        ("3a", ':'),
        ("40", '@'),
        ("7e", '~'),
    ];
    if !word.contains('%') {
        return Cow::Borrowed(word);
    }
    let mut read = String::with_capacity(word.len());
    let mut rest = word;
    while let Some(at) = rest.find('%') {
        read.push_str(&rest[..at]);
        let after = &rest[at + 1..];
        let hidden = HIDING.into_iter().find(|(code, _)| {
            after
                .get(..2)
                .is_some_and(|given| given.eq_ignore_ascii_case(code))
        });
        match hidden {
            Some((_, character)) => {
                read.push(character);
                rest = &after[2..];
            }
            None => {
                read.push('%');
                rest = after;
            }
        }
    }
    read.push_str(rest);
    Cow::Owned(read)
}

fn plain_word(word: &str) -> String {
    let Some(at) = word.find("://") else {
        return without_paths(&without_addresses(word));
    };
    let is_scheme =
        |character: char| character.is_ascii_alphanumeric() || matches!(character, '+' | '-' | '.');
    let before = word[..at].trim_end_matches(is_scheme);
    let scheme = &word[before.len()..at];
    let rest = &word[at + "://".len()..];
    let end = rest
        .find(|character: char| !character.is_ascii_graphic() || is_bracket(character))
        .unwrap_or(rest.len());
    let (link, after) = rest.split_at(end);
    let authority = link.split(['/', '?', '#', '\\']).next().unwrap_or_default();
    let host = authority.rsplit('@').next().unwrap_or_default();
    format!(
        "{}{scheme}://{host}{}",
        plain_word(before),
        plain_word(after)
    )
}

fn is_bracket(character: char) -> bool {
    matches!(character, '|' | '{' | '}' | '*')
}

/// `word` with each mail address in it masked, whatever is around it.
fn without_addresses(word: &str) -> String {
    let is_local = |character: char| {
        character.is_alphanumeric() || matches!(character, '.' | '_' | '%' | '+' | '-')
    };
    let mut masked = String::with_capacity(word.len());
    let mut rest = word;
    while let Some(at) = rest.find('@') {
        let start = rest[..at].trim_end_matches(is_local).len();
        let after = &rest[at + 1..];
        let end = after
            .find(|character: char| {
                !(character.is_alphanumeric() || matches!(character, '.' | '-'))
            })
            .unwrap_or(after.len());
        let domain = after[..end].trim_end_matches(['.', '-']);
        if start < at && domain.contains('.') {
            masked.push_str(&rest[..start]);
            masked.push_str(&mask_email(&rest[start..=at + domain.len()]));
            rest = &after[domain.len()..];
        } else {
            masked.push_str(&rest[..=at]);
            rest = after;
        }
    }
    masked.push_str(rest);
    masked
}

/// `word` with each absolute path in it by its last name alone.
fn without_paths(word: &str) -> String {
    let mut short = String::with_capacity(word.len());
    let mut before = None;
    let mut rest = word;
    while let Some(character) = rest.chars().next() {
        let taken = match path_len(before, rest) {
            Some(len) => {
                short.push_str(&last_name(&rest[..len]));
                len
            }
            None => {
                short.push(character);
                character.len_utf8()
            }
        };
        before = rest[..taken].chars().next_back();
        rest = &rest[taken..];
    }
    short
}

/// How long the absolute path is that `rest` begins with, after `before`; `None` without one.
fn path_len(before: Option<char>, rest: &str) -> Option<usize> {
    let is_inside = |character: char| {
        character.is_ascii_alphanumeric()
            || matches!(
                character,
                '.' | '_' | '-' | '/' | '\\' | '~' | '%' | '+' | '@' | '•' | '…'
            )
    };
    if before.is_some_and(is_inside) {
        return None;
    }
    let end = rest
        .find(|character: char| is_bracket(character) || character == '&')
        .unwrap_or(rest.len());
    let path = &rest[..end];
    let is_separator = |character: char| matches!(character, '/' | '\\');
    let bytes = path.as_bytes();
    let is_drive = bytes.len() > 2
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && is_separator(char::from(bytes[2]));
    // Words in another script are often written one or the other with a slash between.
    let is_rooted = path.starts_with('/')
        && path[1..].contains('/')
        && (before.is_none_or(|character| character.is_ascii())
            || path[1..].starts_with(|character: char| character.is_ascii()));
    let is_at_home =
        path.strip_prefix('~')
            .is_some_and(|after| match after.split_once(is_separator) {
                Some(("", rest)) => rest.contains(is_separator),
                Some(_) => true,
                None => false,
            });
    (is_drive || is_rooted || is_at_home || path.starts_with("\\\\")).then_some(end)
}

fn last_name(path: &str) -> String {
    let name = path
        .trim_end_matches(['/', '\\', '.', ':'])
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or_default();
    if name.is_empty() {
        "…".to_owned()
    } else {
        format!("…/{name}")
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    fn places() -> Places {
        Places::home(Path::new("/Users/me"))
            .and_folder("/Users/me/Dev/app")
            .and_worktree(Some("/Users/me/Dev/app/.claude/worktrees/cm-login-t1"))
    }

    #[test]
    fn places_read_as_a_person_would_say_them() {
        let places = places();
        for (text, shown) in [
            (
                "edit /Users/me/Dev/app/.claude/worktrees/cm-login-t1/src/a.rs",
                "edit src/a.rs",
            ),
            ("cd /Users/me/Dev/app/.claude/worktrees/cm-login-t1", "cd ."),
            ("/Users/me/Dev/app/README.md", "app/README.md"),
            ("see /Users/me/notes.md.", "see ~/notes.md."),
            ("/Users/mey/x and /Users/me", "/Users/mey/x and ~"),
            ("/Users/me/Dev/app-two/x", "~/Dev/app-two/x"),
            ("no place", "no place"),
        ] {
            assert_eq!(places.words(text), shown);
        }
    }

    #[test]
    fn a_text_says_how_long_all_of_it_is() {
        let places = places();
        let cut = places.text("漢字漢字", 7);
        assert_eq!((cut.text.as_str(), cut.total), ("漢字", Some(12)));
        assert_eq!(places.text("漢字", 6).total, None);
        assert_eq!(places.line("/Users/me/漢字", 5), "~/漢");
    }

    #[test]
    fn what_a_program_said_keeps_no_path_address_or_link() {
        let places = places();
        for (text, shown) in [
            (
                "could not run /opt/homebrew/bin/codex: not found",
                "could not run …/codex not found",
            ),
            (
                "signed in as zoe.li@example.com, not here",
                "signed in as z•••@example.com, not here",
            ),
            (
                "open https://claude.ai/login?code=abc#x now",
                "open https://claude.ai now",
            ),
            ("C:\\Users\\me\\codex.exe failed", "…/codex.exe failed"),
            ("\"/etc/passwd\" is there", "\"…/passwd\" is there"),
            ("a/b and 1/2 stay, / too", "a/b and 1/2 stay, / too"),
            ("~/x stays", "~/x stays"),
            ("/Users/me/Dev/other/x is dirty", "…/x is dirty"),
        ] {
            assert_eq!(places.plain(text, 500), shown);
        }
    }

    #[test]
    fn whatever_is_around_a_path_or_an_address_it_is_found() {
        let places = places();
        for (text, shown) in [
            (
                "找不到程式：/opt/homebrew/bin/codex。",
                "找不到程式：…/codex。",
            ),
            ("在/opt/homebrew/bin/codex 裡", "在…/codex 裡"),
            ("（/opt/a/b）", "（…/b）"),
            ("cwd=/opt/a/b&log=/var/log/x", "cwd=…/b&log=…/x"),
            ("ENOENT:/opt/a/b", "ENOENT:…/b"),
            ("{/opt/a/b}|/opt/c/d", "{…/b}|…/d"),
            ("**/opt/a/b**", "**…/b**"),
            ("file:/opt/a/b file:///opt/a/b", "file:…/b file://"),
            ("~zoe/Documents/x", "…/x"),
            ("~\\Documents\\x \\\\nas\\share\\x", "…/x …/x"),
            ("at d:/work/a/b.rs:3", "at …/b.rs:3"),
            ("%2Fopt%2fa%2Fsecret", "…/secret"),
            ("帳號zoe.li@example.com未登入", "帳•••@example.com未登入"),
            ("mail=zoe@example.com/x", "mail=z•••@example.com/x"),
            ("zoe%40example.com", "z•••@example.com"),
            (
                "url=https://me:pw@proxy.example:8080/x?t=1，再試",
                "url=https://proxy.example:8080，再試",
            ),
            (
                "請開https://claude.ai/a?code=1然後登入",
                "請開https://claude.ai然後登入",
            ),
            (
                "是/否/取消 and 1/2/3 and src/a/b.rs",
                "是/否/取消 and 1/2/3 and src/a/b.rs",
            ),
            ("50% of @types/node@latest", "50% of @types/node@latest"),
        ] {
            assert_eq!(places.plain(text, 500), shown, "{text}");
        }
    }

    #[test]
    fn what_comes_with_a_merge_reaches_a_phone_as_it_is_said() {
        const NOTES: &str = include_str!(
            "../../../../../../apps/desktop/src/features/claudeChat/crew/mergeNotes.json"
        );
        let notes: serde_json::Value = serde_json::from_str(NOTES).unwrap();
        let listed = ["secrets", "others"].map(|kind| notes[kind].as_array().unwrap().clone());
        let mut reasons: Vec<serde_json::Value> = listed
            .into_iter()
            .flatten()
            .chain([notes["committed"].clone(), notes["unmerged"].clone()])
            .map(|note| note["reason"].clone())
            .collect();
        reasons.push(notes["goesOn"].clone());
        // A merge refused while its verifier has not given its verdict: phones word it by it.
        reasons.push(notes["verifying"].clone());
        for reason in reasons {
            let reason = reason.as_str().unwrap();
            assert_eq!(places().plain(reason, 2048), reason);
        }
    }

    #[test]
    fn a_word_too_long_to_be_one_is_not_looked_through() {
        let places = places();
        let long = "=~".repeat(MAX_WORD_BYTES);
        assert_eq!(places.plain(&format!("see {long} now"), 500), "see … now");
    }

    #[test]
    fn a_line_that_looks_like_it_holds_a_key_is_not_said() {
        let places = places();
        let key = concat!("sk-", "ant-api03-0123456789abcdefghijABCDEFGH");
        let said = format!("401 from the provider\nheader x-api-key: {key}\ntry again");
        assert_eq!(
            places.plain(&said, 500),
            "401 from the provider\n…\ntry again"
        );
        assert_eq!(places.plain(&format!("bad {key}"), 500), "…");
    }

    #[test]
    fn no_line_of_a_private_key_is_said() {
        let places = places();
        let body = "MIIEvQIBADANBgkqhkiG9w0BAQEFAASCBKcwggSjAgEAAoIBAQC7";
        let said = format!("-----BEGIN PRIVATE KEY-----\n{body}\n-----END PRIVATE KEY-----\nok");
        assert_eq!(places.plain(&said, 500), "…\n…\n…\nok");
        assert_eq!(places.output(&said), "…\n…\n…\nok");
    }

    #[test]
    fn no_line_of_a_private_key_in_a_hunk_is_said() {
        let places = places();
        let lines = [
            " [server]",
            "+-----BEGIN PRIVATE KEY-----",
            "+MIIEvQIBADANBgkqhkiG9w0BAQEFAASCBKcwggSjAgEAAoIBAQC7",
            "+-----END PRIVATE KEY-----",
            "+port = 22",
        ]
        .map(str::to_owned);
        assert_eq!(
            places.output_lines(&lines),
            [" [server]", "…", "…", "…", "+port = 22"]
        );
    }

    #[test]
    fn a_windows_path_reads_the_same_written_either_way() {
        let places = Places::home(Path::new("C:\\Users\\me")).and_folder("C:\\Users\\me\\app");
        assert_eq!(
            places.words("C:\\Users\\me\\app\\a.rs and C:/Users/me/app/a.rs"),
            "app\\a.rs and app/a.rs"
        );
    }

    #[test]
    fn a_root_is_no_place() {
        let places = Places::home(Path::new("/")).and_folder("C:\\");
        assert_eq!(places.words("/etc C:\\x"), "/etc C:\\x");
    }
}
