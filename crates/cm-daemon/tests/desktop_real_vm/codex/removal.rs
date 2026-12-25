//! Codex taken out of the account: with its records kept, with them deleted and everything of
//! the person's own left alone, and while Linux is stopped.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::Duration;

use cm_model::Provider;
use cm_proto::{CodexSetup, InstanceState};

use super::account::Account;
use super::guest::Guest;
use super::talk::{Opening, Talk};
use super::{model, seconds};

const CODEX_LIMIT: Duration = Duration::from_secs(45 * 60);
const LIST_LIMIT: Duration = Duration::from_secs(5 * 60);
const TURN_LIMIT: Duration = Duration::from_secs(2 * 60);

/// Everything the app puts into Linux for Codex. The script that lists what is left of it says
/// nothing once all is gone.
const OURS: [&str; 10] = [
    "/etc/systemd/system/cm-codex.service",
    "/usr/local/bin/codex",
    "/usr/local/lib/cm/codex",
    "/usr/local/libexec/cm/codex-serve",
    "/usr/local/libexec/cm/codex-service",
    "/usr/local/libexec/cm/codex-renew",
    "/usr/local/libexec/cm/codex-busy",
    "/usr/local/libexec/cm/codex-settings",
    "/etc/cm/codex-servers.json",
    "/etc/codex",
];

/// The person's own, beside what goes and with names like it.
const OWN: &str = r#"set -eu
put() { sudo -n mkdir -p "$(dirname "$1")"; echo "mine: $1" | sudo -n tee "$1" >/dev/null; }
mkdir -p ~/.codex-mine
echo notes > ~/.codex-mine/notes.txt
echo notes > ~/codex-notes.txt
put /usr/local/bin/codex-mine
put /usr/local/lib/codex/0.179.0/bin/codex
put /usr/local/lib/cm-mine/file
put /usr/local/libexec/codex
put /opt/codex/notes.md"#;

/// Each file with its mode, owner and digest, each link with where it leads, each folder.
const LIST: &str = r#"export LC_ALL=C
for place in /etc /usr/local /opt /srv /root /home; do
  sudo -n find "$place" -xdev -type f -printf '%m %u:%g ' -exec sha256sum {} \; 2>/dev/null |
    sed 's/^\([^ ]* [^ ]* [0-9a-f]*\)  /\1\t/'
  sudo -n find "$place" -xdev -type l -printf 'link %l\t%p\n' 2>/dev/null
  sudo -n find "$place" -xdev -type d -printf 'folder %m %u:%g\t%p\n' 2>/dev/null
done"#;

type Listed = BTreeMap<String, String>;

async fn list(guest: &Guest, name: &str) -> Result<Listed, String> {
    // Too long to come over the terminal's stream.
    let file = guest.folder.join(name);
    let script = format!("{{ {LIST}\n}} > {name}");
    guest.sh_within(&script, LIST_LIMIT).await?;
    let text = std::fs::read_to_string(&file).map_err(|error| error.to_string())?;
    let entries = text.lines().filter_map(|line| line.rsplit_once('\t'));
    Ok(entries
        .map(|(what, path)| (path.to_owned(), what.to_owned()))
        .collect())
}

async fn left_of_ours(guest: &Guest) -> Result<String, String> {
    let script = format!(
        "ls -d {} 2>/dev/null; systemctl is-active cm-codex.service; pgrep -l codex; true",
        OURS.join(" ")
    );
    guest.sh(&script).await
}

fn files_in(folder: &Path) -> usize {
    std::fs::read_dir(folder).map_or(0, |entries| entries.flatten().count())
}

async fn records(guest: &Guest) -> Result<BTreeSet<String>, String> {
    let said = guest.sh("cd ~/.codex && find . -type f").await?;
    Ok(said.lines().map(str::to_owned).collect())
}

/// What Codex clears away itself as it ends: what SQLite takes back into a database, and its
/// locks, snapshots of a shell and temporary files.
fn goes_with_codex(path: &str) -> bool {
    path.ends_with(".sqlite-wal")
        || path.ends_with(".sqlite-shm")
        || ["./thread-writer-locks/", "./shell_snapshots/", "./tmp/"]
            .iter()
            .any(|place| path.starts_with(place))
}

/// The program goes, what the person has of it stays, and is taken up again.
pub async fn keeping(account: &Account, guest: &Guest) -> Result<(), String> {
    let report = &account.report;
    account.start().await?;
    ready(account).await?;
    model::install(guest).await?;
    let said = "count 20 20 #kept";
    let old = Talk::open(account, "before", Opening::new(&guest.folder, said)).await?;
    old.until_answered(said, TURN_LIMIT).await?;
    let session = old.session();
    let before = records(guest).await?;
    let took = account.remove(Provider::Codex, false).await?;
    let left = left_of_ours(guest).await?;
    report.check(
        "Codex is out, and nothing of the app's is left",
        left == "inactive",
        format!("after {}: {}", seconds(took), left.replace('\n', "; ")),
    );
    report.line(format!("the open tab then: {}", old.seen().words()));
    let after = records(guest).await?;
    let gone: Vec<_> = before.difference(&after).collect();
    report.check(
        "~/.codex stays",
        !before.is_empty() && gone.iter().all(|path| goes_with_codex(path)),
        format!("{} files before, gone: {gone:?}", before.len()),
    );
    let since = report.elapsed();
    account.add(Provider::Codex).await?;
    ready(account).await?;
    report.line(format!(
        "Codex is back after {}",
        seconds(report.elapsed() - since)
    ));
    let going_on = Opening::going_on(&guest.folder, &session);
    let talk = Talk::open(account, "after", going_on).await?;
    talk.until("the old words are there", TURN_LIMIT, |seen| {
        seen.times_said(said) == 1
    })
    .await?;
    old.close().await?;
    let again = "count 5 20 #back";
    talk.say(again).await?;
    talk.until_answered(again, TURN_LIMIT).await?;
    let answer = talk.seen().turn(again).map(|turn| turn.answer());
    report.check(
        "the conversation from before goes on",
        answer.as_deref() == Some("1 2 3 4 5"),
        format!("{answer:?}"),
    );
    talk.close().await
}

/// Everything of Codex goes, what this computer kept of its conversations in `kept` too, and
/// nothing else changes by a byte.
pub async fn deleting(account: &Account, guest: &Guest, kept: &Path) -> Result<(), String> {
    let report = &account.report;
    guest.sh(OWN).await?;
    let before = list(guest, "before.txt").await?;
    let copies = files_in(kept);
    let took = account.remove(Provider::Codex, true).await?;
    let after = list(guest, "after.txt").await?;
    let home = guest.sh("printf %s ~").await?;
    let records = format!("{home}/.codex");
    let is_ours = |path: &str| {
        let below = |place: &str| path == place || path.starts_with(&format!("{place}/"));
        // The folder that held it goes as well once it is empty.
        below(&records) || path == "/usr/local/lib/cm" || OURS.iter().any(|place| below(place))
    };
    let gone: Vec<_> = before
        .keys()
        .filter(|path| !after.contains_key(*path))
        .collect();
    let others: Vec<_> = gone.iter().filter(|path| !is_ours(path)).collect();
    let changed: Vec<_> = after
        .iter()
        .filter(|(path, what)| before.get(*path) != Some(*what))
        .map(|(path, _)| path)
        .collect();
    let left: Vec<_> = after.keys().filter(|path| is_ours(path)).collect();
    report.check(
        "all of Codex is gone",
        left.is_empty() && !gone.is_empty(),
        format!(
            "after {}: {} entries went, left {left:?}",
            seconds(took),
            gone.len()
        ),
    );
    report.check(
        "what this computer kept of its conversations is gone too",
        copies > 0 && files_in(kept) == 0,
        format!("{copies} copies before, {} now", files_in(kept)),
    );
    report.check(
        "nothing else is gone or changed by a byte",
        others.is_empty() && changed.is_empty(),
        format!(
            "{} entries looked at; gone {others:?}, new or changed {changed:?}",
            before.len()
        ),
    );
    Ok(())
}

/// Linux starts for it, and it is gone at once.
pub async fn stopped(account: &Account, guest: &Guest) -> Result<(), String> {
    let report = &account.report;
    account.add(Provider::Codex).await?;
    ready(account).await?;
    guest.sh("mkdir -p ~/.codex && touch ~/.codex/mine").await?;
    account.stop().await?;
    let took = account.remove(Provider::Codex, true).await?;
    let state = account.status().state;
    report.line(format!("gone after {}; Linux is {state:?}", seconds(took)));
    if state != InstanceState::Running {
        account.start().await?;
    }
    let left = left_of_ours(guest).await?;
    let records = guest.sh("ls -d ~/.codex 2>/dev/null || true").await?;
    report.check(
        "removed from an account that was stopped",
        left == "inactive" && records.is_empty(),
        format!("left: {} {records}", left.replace('\n', "; ")),
    );
    Ok(())
}

async fn ready(account: &Account) -> Result<Duration, String> {
    account
        .until_codex("Codex is there", CODEX_LIMIT, |codex| {
            codex.setup == CodexSetup::Ready
        })
        .await
}
