//! Looks for what a sign-in or a secret answer must not leave behind. Only how often it is there
//! is ever said, and in which file.

use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

use super::guest::Guest;
use crate::report::Report;

/// Linux's disks are larger, and are searched from inside.
const MAX_FILE: u64 = 256 << 20;
const CHUNK: usize = 1 << 20;

pub struct Trace {
    name: &'static str,
    text: String,
}

impl Trace {
    pub fn new(name: &'static str, text: String) -> Self {
        Self { name, text }
    }
}

/// Every log, database and other file of the daemon below `root`; `of`: what left them.
pub fn search(report: &Report, root: &Path, of: &str, traces: &[Trace]) {
    let mut files = Vec::new();
    collect(root, &mut files);
    let (mut read, mut left_out, mut found) = (0_u64, Vec::new(), Vec::new());
    for (path, size) in &files {
        if *size > MAX_FILE {
            left_out.push(path.display().to_string());
            continue;
        }
        read += size;
        for (trace, times) in traces.iter().zip(times_in(path, traces)) {
            if times > 0 {
                found.push(format!(
                    "{} {times} times in {}",
                    trace.name,
                    path.display()
                ));
            }
        }
    }
    report.line(format!(
        "searched {} files, {} KiB, for {} traces; left out for their size: {left_out:?}",
        files.len() - left_out.len(),
        read / 1024,
        traces.len()
    ));
    report.check(
        &format!("no log, database or other file of the daemon has any of {of}"),
        found.is_empty(),
        if found.is_empty() {
            "none".to_owned()
        } else {
            found.join("; ")
        },
    );
}

fn collect(folder: &Path, files: &mut Vec<(PathBuf, u64)>) {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_dir() {
            collect(&entry.path(), files);
        } else if kind.is_file()
            && let Ok(about) = entry.metadata()
        {
            files.push((entry.path(), about.len()));
        }
    }
}

/// How often each trace is in the file, also across the edges of what is read at once.
fn times_in(path: &Path, traces: &[Trace]) -> Vec<usize> {
    let mut times = vec![0; traces.len()];
    let Ok(mut file) = File::open(path) else {
        return times;
    };
    let longest = traces.iter().map(|trace| trace.text.len()).max();
    let kept = longest.unwrap_or(1).saturating_sub(1);
    let mut text: Vec<u8> = Vec::with_capacity(CHUNK + kept);
    loop {
        let before = text.len();
        let Ok(count) = file.by_ref().take(CHUNK as u64).read_to_end(&mut text) else {
            return times;
        };
        if count == 0 {
            return times;
        }
        for (trace, times) in traces.iter().zip(&mut times) {
            let needle = trace.text.as_bytes();
            let from = before.saturating_sub(needle.len().saturating_sub(1));
            let places = text[from..].windows(needle.len());
            *times += places.filter(|place| *place == needle).count();
        }
        let start = text.len().saturating_sub(kept);
        text.drain(..start);
    }
}

/// Looks in the account's Linux too, from inside. What the official program itself notes there is
/// its own affair, and only said. `pages`: ours, to tell which of them is found.
pub async fn search_linux(
    report: &Report,
    guest: &Guest,
    pages: &[(&str, &str)],
) -> Result<(), String> {
    // Of the journal only the program and the field. An address with a value is looked for:
    // `sudo` notes the search itself, which has none.
    const SEARCH: &str = r#"text='oauth/authorize\?[a-z_]+=|code_challenge=[A-Za-z0-9_-]{20,}'
journal='import collections, json, re, sys
text, found = re.compile(sys.argv[2]), collections.Counter()
def words(value):
    if not isinstance(value, list):
        return value or ""
    is_bytes = all(isinstance(item, int) for item in value)
    return bytes(value).decode(errors="replace") if is_bytes else " ".join(map(words, value))
for line in sys.stdin:
    note = json.loads(line)
    program = words(note.get("SYSLOG_IDENTIFIER") or note.get("_COMM"))
    found.update((field, program) for field in note if text.search(words(note[field])))
for (field, program), times in sorted(found.items()):
    print(f"{sys.argv[1]}{field} of {program} in the journal, {times} times")'
notes() { sudo -n journalctl --no-pager --all -o json 2>/dev/null | python3 -I -c "$journal" "$@"; }
notes 'only by name: ' 'oauth/authorize|code_challenge'
notes '' "$text"
while [ "$#" -gt 1 ]; do notes "$1: " "$2"; shift 2; done
for place in /var/log /tmp /run /etc /usr/local ~/.codex ~/.claude; do
  [ -e "$place" ] || continue
  sudo -n find "$place" -xdev -type f -size -200M -exec grep -laE "$text" {} + 2>/dev/null
done
true"#;
    let pages = pages
        .iter()
        .map(|(name, told)| format!(" '{name}' '{told}'"));
    let script = format!("set --{}\n{SEARCH}", pages.collect::<String>());
    let said = guest.sh(&script).await?;
    report.line(format!("in Linux: {}", said.replace('\n', "; ")));
    let ours = said
        .lines()
        .filter(|line| !line.starts_with("only by name: ") && !line.contains("/.codex/"));
    let ours: Vec<_> = ours.collect();
    report.check(
        "nothing outside ~/.codex in Linux has any of a sign-in",
        ours.is_empty(),
        format!("{ours:?}"),
    );
    Ok(())
}
