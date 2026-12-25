//! What goes along with an account that has Codex and what does not, against in-process daemons. To
//! another computer: whoever exports it is asked about what the copy leaves behind before any of
//! it is made, no conversation arrives, and somebody has to sign in to its Codex there. To another
//! disk: everything. And what is kept here of its conversations is gone with it, or with its Codex.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use cm_daemon::testing::{self, CodexPerson};
use cm_model::{BackupPassword, InstanceId};
use cm_proto::{
    CodexSetup, CodexSignIn, CreateAccountArchive, DeleteInstance, DiskMoveOutcome, DiskTarget,
    ErrorCode, Event, MoveDisk, OpenAccountArchive, method,
};
use common::codex::{
    Talks, Work, codex, signed_in, start, stop, times_asked, until_installed, window,
};
use common::disks::Disk;
use common::real::RealDaemon;
use common::{TestDaemon, canonical, eventually, next_event};

const ZOE: &str = "zoe@example.com";
const TALK: &str = "01a2a27a-e147-7863-b5d1-9c1962e8cee8";
/// Two daemons of one process do not make or read archives at the same time.
static ARCHIVE_TEST: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn password() -> BackupPassword {
    BackupPassword::from("portable account password".to_owned())
}

fn export(id: InstanceId, path: &Path) -> CreateAccountArchive {
    CreateAccountArchive {
        instance_id: id,
        path: path.to_str().unwrap().into(),
        password: password(),
        overwrite: false,
        without_browser: false,
        without_codex_worktrees: false,
        operation: None,
    }
}

fn open(path: &Path) -> OpenAccountArchive {
    OpenAccountArchive {
        path: path.to_str().unwrap().into(),
        password: password(),
        operation: None,
    }
}

#[tokio::test]
async fn worktrees_that_stay_behind_are_asked_about_before_anything_is_copied() {
    let _archive_test = ARCHIVE_TEST.lock().await;
    let (daemon, client, id) = RealDaemon::with_ready_codex_account("Work").await;
    start(&client, id).await;
    stop(&client, id).await;
    let hypervisor = Arc::clone(&daemon.hypervisor);
    hypervisor.os.lock().unwrap().codex_worktrees = 3;
    let runs = || {
        let os = hypervisor.os.lock().unwrap();
        (os.archive_copier_runs(true), os.archive_copier_runs(false))
    };
    let folder = tempfile::tempdir().unwrap();
    let path = canonical(folder.path()).join("work.cmaccount");
    let mut asked = export(id, &path);
    let refused = client.call::<method::AccountArchiveCreate>(asked.clone());
    let refused = refused.await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::CodexWorktreesLeftOut);
    assert_eq!(refused.param("count"), Some("3"));
    assert_eq!(runs(), (1, 0), "nothing was copied");
    assert!(!path.exists());

    asked.without_codex_worktrees = true;
    let went_on = client.call::<method::AccountArchiveCreate>(asked).await;
    let failure = went_on.unwrap_err();
    assert_ne!(
        failure.code,
        ErrorCode::CodexWorktreesLeftOut,
        "the scripted Linux has no disk to copy: {failure:?}"
    );
    assert_eq!(runs(), (2, 1));
    daemon.stop().await;
}

/// `Work`, signed in to Codex, with a conversation that is kept on this computer.
async fn with_a_talk() -> Talks {
    let given = Talks::new().await;
    given.has(TALK, 0);
    let guest = given.work.guest();
    guest.put_turns(TALK, &[("Fix the login page", "The form had no action.")]);
    guest.set_person(CodexPerson::SignedIn(ZOE.into()));
    given.start().await;
    given.until_listed(&[TALK]).await;
    let work = &given.work;
    work.until(|codex| codex.sign_in == signed_in(ZOE)).await;
    let folder = work.daemon.paths.instance_dir(work.id);
    let kept = folder
        .join("codex-conversations")
        .join(format!("{TALK}.jsonl"));
    eventually(|| async { kept.is_file() }).await;
    stop(&work.window, work.id).await;
    given
}

#[tokio::test]
async fn it_arrives_without_conversations_and_asks_for_the_sign_in_until_somebody_signs_in() {
    let _archive_test = ARCHIVE_TEST.lock().await;
    let given = with_a_talk().await;
    let files = tempfile::tempdir().unwrap();
    let path = canonical(files.path()).join("work.cmaccount");
    let asked = export(given.work.id, &path);
    let created = given
        .work
        .window
        .call::<method::AccountArchiveCreate>(asked);
    let summary = created.await.unwrap().summary;
    assert!(summary.has_claude && summary.has_codex);
    // The one that was copied is as before.
    assert_eq!(given.work.codex().await.sign_in, signed_in(ZOE));
    assert_eq!(given.listed().await, [TALK]);

    let there = TestDaemon::start().await;
    let window = window(&there).await;
    let imported = window.call::<method::AccountArchiveImport>(open(&path));
    let work = Work {
        id: imported.await.unwrap().id,
        window,
        daemon: there,
    };
    let codex = work.codex().await;
    assert_eq!(codex.sign_in, CodexSignIn::LeftBehind);
    assert_eq!((codex.setup, codex.version), (CodexSetup::Waiting, None));
    let folder = work.daemon.paths.instance_dir(work.id);
    assert!(!folder.join("codex-conversations").exists());
    let index = work.ask::<method::ConversationsIndex>().await.unwrap();
    assert_eq!(index.conversations, []);

    let work = work.restart().await;
    assert_eq!(work.codex().await.sign_in, CodexSignIn::LeftBehind);
    // Codex itself says no more than that nobody is signed in.
    start(&work.window, work.id).await;
    until_installed(&work.window, work.id).await;
    let guest = work.guest();
    eventually(|| async { times_asked(&guest, "account/read") > 0 }).await;
    let looked = work.ask::<method::CodexRefresh>().await.unwrap();
    assert_eq!(looked.sign_in, CodexSignIn::LeftBehind);

    guest.set_person(CodexPerson::SignedIn(ZOE.into()));
    let looked = work.ask::<method::CodexRefresh>().await.unwrap();
    assert_eq!(looked.sign_in, signed_in(ZOE));
    guest.set_person(CodexPerson::Nobody);
    let looked = work.ask::<method::CodexRefresh>().await.unwrap();
    assert_eq!(looked.sign_in, CodexSignIn::SignedOut, "as anywhere else");
    work.daemon.stop().await;
    given.work.daemon.stop().await;
}

/// The files below `folder` that are named after the conversation, whatever goes meanwhile.
fn kept_below(folder: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            found.extend(kept_below(&path));
        } else if entry.file_name().to_string_lossy().contains(TALK) {
            found.push(path);
        }
    }
    found
}

/// How many rows the database has about the Codex of any account.
fn rows(work: &Work) -> i64 {
    let database = rusqlite::Connection::open(work.daemon.paths.state_db()).unwrap();
    let count =
        "SELECT (SELECT count(*) FROM codex_accounts) + (SELECT count(*) FROM codex_threads)";
    database.query_row(count, [], |row| row.get(0)).unwrap()
}

#[tokio::test]
async fn what_is_kept_here_is_gone_with_the_account() {
    let given = with_a_talk().await;
    let work = &given.work;
    let data = work.daemon.paths.data_dir();
    assert_eq!(kept_below(data).len(), 1);
    assert!(rows(work) >= 2);
    let delete = DeleteInstance {
        id: work.id,
        confirm: "claude1".into(),
        delete_proxy: false,
    };
    let deleted = work.window.call::<method::InstanceDelete>(delete).await;
    deleted.unwrap();
    // Its folder is put aside at once and erased behind that.
    eventually(|| async { kept_below(data).is_empty() }).await;
    assert!(!work.daemon.paths.instance_dir(work.id).exists());
    assert_eq!(rows(work), 0);
    let gone = work.ask::<method::CodexRefresh>().await.unwrap_err();
    assert_eq!(gone.code, ErrorCode::NotFound);
    given.work.daemon.stop().await;
}

#[tokio::test]
async fn what_is_kept_here_is_gone_with_codex_where_its_records_go() {
    let given = with_a_talk().await;
    let work = &given.work;
    let data = work.daemon.paths.data_dir();
    // They are there for when it comes back.
    work.remove_codex(false).await.unwrap();
    assert_eq!((kept_below(data).len(), rows(work)), (1, 0));
    work.add_codex().await.unwrap();
    given.until_listed(&[TALK]).await;
    work.remove_codex(true).await.unwrap();
    assert_eq!(kept_below(data), Vec::<PathBuf>::new());
    let folder = work.daemon.paths.instance_dir(work.id);
    assert!(folder.exists() && !folder.join("codex-conversations").exists());
    assert_eq!(rows(work), 0);
    given.work.daemon.stop().await;
}

#[tokio::test]
async fn on_another_disk_it_is_as_it_was_and_what_is_kept_here_stays_here() {
    let (daemon, client, id) = RealDaemon::with_ready_codex_account("Work").await;
    start(&client, id).await;
    until_installed(&client, id).await;
    stop(&client, id).await;
    let before = codex(&client, id).await;
    let folder = daemon.daemon.paths.instance_dir(id);
    let kept = folder.join("codex-conversations");
    cm_platform::create_private_dir(&kept).unwrap();
    let kept = kept.join(format!("{TALK}.jsonl"));
    std::fs::write(&kept, b"what was said").unwrap();

    let disk = Disk::new();
    let mut events = client.subscribe(None).await.unwrap();
    let asked = MoveDisk {
        instance: id.to_string(),
        to: DiskTarget::Folder {
            path: disk.mounted.to_str().unwrap().to_owned(),
        },
    };
    let asked = client.call::<method::InstanceMoveDisk>(asked).await;
    asked.unwrap();
    let ended = next_event(
        &mut events,
        |event| matches!(event, Event::DiskMoveEnded(ended) if ended.instance == id),
    );
    let Event::DiskMoveEnded(ended) = ended.await else {
        unreachable!();
    };
    let outcome = &ended.outcome;
    assert!(
        matches!(outcome, DiskMoveOutcome::Moved { .. }),
        "{outcome:?}"
    );
    // Only Linux went: nothing of this computer's is on a disk that may go elsewhere.
    assert!(disk.account(id).is_dir());
    assert_eq!(kept_below(&disk.mounted), Vec::<PathBuf>::new());
    assert_eq!(std::fs::read(&kept).unwrap(), b"what was said");
    assert_eq!(codex(&client, id).await, before);

    start(&client, id).await;
    until_installed(&client, id).await;
    let data = daemon.daemon.paths.data_dir();
    testing::codex_ready(data, id).await.unwrap().unwrap();
    daemon.stop().await;
}
