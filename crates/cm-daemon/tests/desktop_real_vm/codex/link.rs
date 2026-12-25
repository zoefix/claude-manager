//! A person's first steps in the app: a proxy by its share link, an account behind it, with Codex,
//! that goes by the proxy's time zone, and a change to a file of the folder they chose
//! (`CM_CHAIN_FOLDER`, or the shared one), which the offline model asks for. Nothing of it stays in
//! that folder, also when the model goes away half way.

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

use cm_proto::{CodexSetup, CodexSignIn, SetupState};

use super::account::Account;
use super::served::Served;
use super::setup::{is_set_up, says_who_is_missing};
use super::talk::{Opening, Talk};
use super::{browser, disk_used, model, part, seconds};

pub const ACCOUNT: &str = "Begun";
const SETUP_LIMIT: Duration = Duration::from_secs(45 * 60);
const LOOK_LIMIT: Duration = Duration::from_secs(60);
const TURN_LIMIT: Duration = Duration::from_secs(2 * 60);
/// For a question that never comes.
const BROKEN_LIMIT: Duration = Duration::from_secs(15);
/// Names as the people have who use the app.
const FILE: &str = "\u{7ec3}\u{4e60}.txt";
const THEIRS: &str = "a file of the person's own\n";

/// A file of this check's own, which goes with it however that ends.
struct OwnFile(PathBuf);

impl OwnFile {
    /// In a folder that may be a person's own: never over a file of theirs.
    fn create(path: PathBuf, text: &str) -> std::io::Result<Self> {
        let mut file = std::fs::File::create_new(&path)?;
        let own = Self(path);
        file.write_all(text.as_bytes())?;
        Ok(own)
    }

    fn text(&self) -> String {
        std::fs::read_to_string(&self.0).unwrap_or_default()
    }
}

impl Drop for OwnFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

pub async fn begin() {
    let served = Served::find("link", "a person's first steps").await;
    let (report, folder) = (&served.report, served.folder());
    let account = served.new_account(ACCOUNT, true).await;
    part(report, "first steps", set_up(&served, &account, &folder)).await;
    part(report, "the offline model", bring_model(&account, &folder)).await;
    part(
        report,
        "a change to a file",
        change(&account, &folder, "#link", TURN_LIMIT),
    )
    .await;
    part(
        report,
        "a change that breaks half way",
        broken(&account, &folder),
    )
    .await;
    part(report, "the browser to sign in with", async {
        let took = browser::is_there(&account.guest(folder.clone())).await?;
        report.check("the browser is there", true, seconds(took));
        Ok(())
    })
    .await;
    drop(account);
    report.finish();
}

async fn set_up(served: &Served, account: &Account, folder: &Path) -> Result<(), String> {
    let report = &account.report;
    let began = report.elapsed();
    let after = || seconds(report.elapsed() - began);
    account.start().await?;
    report.line(format!("Linux runs after {}", after()));
    account
        .until("Claude Code is set up", SETUP_LIMIT, is_set_up)
        .await?;
    report.check(
        "Claude Code is ready",
        account.status().setup == Some(SetupState::Done),
        after(),
    );
    account
        .until_codex("Codex is there", SETUP_LIMIT, |codex| {
            codex.setup == CodexSetup::Ready
        })
        .await?;
    report.check("Codex is ready", true, after());
    account
        .until_codex("who is signed in is known", LOOK_LIMIT, |codex| {
            codex.sign_in == CodexSignIn::SignedOut
        })
        .await?;
    let guest = account.guest(folder.to_owned());
    let facts = guest.facts().await?;
    report.line(format!("{}; {}", facts.disk(), facts.memory()));
    let place = served.home.root.join("instances");
    let taken = disk_used(&place.join(account.id.to_string())) / 1024;
    report.line(format!("on this Mac the account takes {taken} MiB"));
    let zone = guest.sh("cat /etc/timezone").await?;
    report.check("it goes by the proxy's time zone", !zone.is_empty(), zone);
    says_who_is_missing(account, &guest).await
}

/// Files of the person's by the names of the model's own are none of its business.
async fn bring_model(account: &Account, folder: &Path) -> Result<(), String> {
    let theirs: std::io::Result<Vec<_>> = model::FILES
        .iter()
        .map(|name| OwnFile::create(folder.join(name), THEIRS))
        .collect();
    let theirs = theirs.map_err(|error| format!("{}: {error}", folder.display()))?;
    let before = names_in(folder);
    model::install(&account.guest(folder.to_owned())).await?;
    let after = names_in(folder);
    account.report.check(
        "the model answers, and the person's folder is as it was",
        before == after && theirs.iter().all(|file| file.text() == THEIRS),
        format!("{after:?}"),
    );
    Ok(())
}

fn names_in(folder: &Path) -> BTreeSet<OsString> {
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    entries.map(|entry| entry.file_name()).collect()
}

/// Its tab is closed again, however it went.
async fn change(
    account: &Account,
    folder: &Path,
    tag: &str,
    limit: Duration,
) -> Result<(), String> {
    let file = OwnFile::create(folder.join(FILE), "one\ntwo\nthree\n");
    let file = file.map_err(|error| error.to_string())?;
    let said = format!("edit {FILE} two 2 {tag}");
    let talk = Talk::open(account, "change", Opening::new(folder, &said)).await?;
    let changed = async {
        let (card, words) = talk.until_asked(&said, limit).await?;
        let is_as_it_was = file.text().contains("two");
        talk.answer(&card, true).await?;
        talk.until_answered(&said, limit).await?;
        account.report.check(
            "it asks before it changes the file, and changes it then",
            is_as_it_was && file.text() == "one\n2\nthree\n",
            words,
        );
        Ok::<(), String>(())
    };
    let changed = changed.await;
    talk.close().await?;
    changed
}

/// The model is gone when it is asked for the change, so the step fails with its file made.
async fn broken(account: &Account, folder: &Path) -> Result<(), String> {
    let guest = account.guest(folder.to_owned());
    model::has_it(&guest, "stop").await?;
    let changed = change(account, folder, "#broken", BROKEN_LIMIT).await;
    let is_left = folder.join(FILE).exists();
    model::has_it(&guest, "start").await?;
    account.report.check(
        "it leaves no file behind",
        changed.is_err() && !is_left,
        format!("there: {is_left}; {changed:?}"),
    );
    Ok(())
}
