use std::fs;
use std::io::Write;
use std::time::Duration;

use cm_conversations::{Folder, project_key};
use cm_platform::folder_events::{KERNEL_DROPPED, MUST_SCAN_SUBDIRS, ROOT_CHANGED, USER_DROPPED};

use super::*;

const APP: &str = "/Users/me/work/app";
const FIRST: &str = "0b7c6f2e-8d1a-4c3b-9e5f-1a2b3c4d5e6f";
const SECOND: &str = "1c8d7a3f-9e2b-4d4c-8f60-2b3c4d5e6f70";
const THIRD: &str = "2d9e8b40-af3c-4e5d-9071-3c4d5e6f7081";
const FOURTH: &str = "3eaf9c51-b04d-4f6e-8182-4d5e6f708192";
const LATER: &str = "aaaaaaaa-b04d-4f6e-8182-4d5e6f708192";
const LAST: &str = "ffffffff-b04d-4f6e-8182-4d5e6f708192";

/// What the watch says when events were lost or its folder was moved.
const LOST: u32 = MUST_SCAN_SUBDIRS | USER_DROPPED | KERNEL_DROPPED | ROOT_CHANGED;
/// How long a test waits before it calls the watch broken; how soon it tells is never checked.
const PATIENCE: Duration = Duration::from_secs(5 * 60);
/// Time to read that no read uses up, however busy the computer is.
const AMPLE: Duration = Duration::from_secs(60 * 60);

struct Scratch {
    _directory: tempfile::TempDir,
    layout: HostLayout,
    /// When its lists are built, so that a slow test alone never makes one a minute old.
    now: Instant,
}

impl Scratch {
    fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();
        let library = directory.path().join("library");
        let private = directory.path().join("private");
        fs::create_dir_all(&library).unwrap();
        fs::create_dir_all(&private).unwrap();
        Self {
            layout: HostLayout {
                library,
                private,
                rules: Rules::new(vec![Folder::new(APP, APP)]),
            },
            _directory: directory,
            now: Instant::now(),
        }
    }

    fn transcript(&self, path: &Path, cwd: Option<&str>, text: &str, mtime: u64) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut record = serde_json::json!({
            "type": "user",
            "timestamp": "2026-11-17T08:00:00.000Z",
            "message": {"role": "user", "content": text}
        });
        if let Some(cwd) = cwd {
            record["cwd"] = cwd.into();
        }
        fs::write(path, format!("{record}\n")).unwrap();
        touch(path, mtime);
    }

    fn library(&self, folder: &str, session: &str) -> PathBuf {
        self.layout
            .library
            .join(project_key(folder))
            .join(format!("{session}.jsonl"))
    }

    fn own(&self, folder: &str, session: &str) -> PathBuf {
        self.layout
            .private
            .join(project_key(folder))
            .join(format!("{session}.jsonl"))
    }

    fn scan(&self, memo: &mut HostMemo) -> HostScan {
        scan(&self.layout, memo, AMPLE)
    }
}

fn touch(path: &Path, seconds: u64) {
    fs::File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(seconds))
        .unwrap();
}

fn sessions(scan: &HostScan) -> Vec<&str> {
    scan.found
        .iter()
        .map(|found| found.session.as_str())
        .collect()
}

#[test]
fn the_view_s_conversations_are_listed_newest_first() {
    let scratch = Scratch::new();
    let src = format!("{APP}/src");
    scratch.transcript(
        &scratch.library(APP, FIRST),
        Some(APP),
        "Fix the login",
        100,
    );
    scratch.transcript(&scratch.library(&src, SECOND), Some(&src), "Tidy up", 300);
    scratch.transcript(
        &scratch.own("/home/zoe/notes", THIRD),
        Some("/home/zoe/notes"),
        "Plan the week",
        200,
    );
    // Not conversations of the list: a subagent's record, a link, a name that is no id.
    scratch.transcript(
        &scratch.library(APP, &format!("{FIRST}/subagents/agent-1")),
        Some(APP),
        "sub",
        900,
    );
    #[cfg(unix)]
    std::os::unix::fs::symlink(scratch.library(APP, FIRST), scratch.library(APP, FOURTH)).unwrap();
    scratch.transcript(&scratch.library(APP, "notes"), Some(APP), "x", 900);

    let found = scratch.scan(&mut HostMemo::default());
    assert!(!found.is_partial);
    assert_eq!(sessions(&found), [SECOND, THIRD, FIRST]);
    let first = &found.found[2];
    assert_eq!(first.cwd, APP);
    assert_eq!(first.prompt.as_deref(), Some("Fix the login"));
    assert!(first.is_library);
    assert!(!found.found[1].is_library, "the account's own");
    assert_eq!(first.updated_at.as_second(), 100);
}

#[test]
fn a_transcript_of_commands_claude_answered_is_listed_as_it_is() {
    let scratch = Scratch::new();
    let path = scratch.library(APP, FIRST);
    let text = "<command-name>/code-review</command-name><command-args>the login</command-args>";
    scratch.transcript(&path, Some(APP), text, 100);
    let reply = serde_json::json!({
        "type": "assistant",
        "message": {"role": "assistant", "content": [{"type": "text", "text": "Two things."}]}
    });
    let mut file = fs::File::options().append(true).open(&path).unwrap();
    writeln!(file, "{reply}").unwrap();
    drop(file);
    touch(&path, 100);
    scratch.transcript(
        &scratch.library(APP, SECOND),
        Some(APP),
        "<command-name>/model</command-name>",
        200,
    );

    // The daemon starts with nothing noted, so one an older app left out needs no change.
    let found = scratch.scan(&mut HostMemo::default());
    assert_eq!(sessions(&found), [FIRST]);
    assert_eq!(
        found.found[0].prompt.as_deref(),
        Some("/code-review the login")
    );
}

#[test]
fn a_transcript_that_begins_with_large_pictures_is_listed_where_it_started() {
    let scratch = Scratch::new();
    let src = format!("{APP}/src");
    for (session, cwd, length, mtime) in [
        (FIRST, APP, 1536 * 1024, 200),
        (SECOND, &src, 17 * 1024 * 1024, 100),
    ] {
        // As Claude Code writes a message down: where comes after what it holds.
        let data = "A".repeat(length);
        let picture = format!(r#"{{"type":"image","source":{{"type":"base64","data":"{data}"}}}}"#);
        let words = r#"{"type":"text","text":"[Image #1] Why is this red?"}"#;
        let message = format!(r#"{{"role":"user","content":[{words},{picture}]}}"#);
        let reply = serde_json::json!({
            "type": "assistant",
            "cwd": cwd,
            "message": {"content": [{"type": "text", "text": "I see."}]}
        });
        let path = scratch.library(cwd, session);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(
            &path,
            format!("{{\"type\":\"user\",\"message\":{message},\"cwd\":\"{cwd}\"}}\n{reply}\n"),
        )
        .unwrap();
        touch(&path, mtime);
    }
    let found = scratch.scan(&mut HostMemo::default());
    assert_eq!(sessions(&found), [FIRST, SECOND]);
    for (conversation, cwd) in found.found.iter().zip([APP, &src]) {
        assert_eq!(conversation.cwd, cwd);
        assert_eq!(conversation.prompt.as_deref(), Some("Why is this red?"));
    }
}

#[test]
fn only_what_the_view_shows_is_listed() {
    let scratch = Scratch::new();
    // A sibling folder with the same project code, and one outside every shared folder.
    let sibling = "/Users/me/work/app-old";
    scratch.transcript(&scratch.library(sibling, FIRST), Some(sibling), "Old", 100);
    scratch.transcript(
        &scratch.library("/Users/me/other", SECOND),
        Some("/Users/me/other"),
        "Other",
        100,
    );
    // In a folder that belongs (its first records do), one that started elsewhere is not the
    // account's.
    scratch.transcript(&scratch.library(APP, THIRD), Some(APP), "Mine", 300);
    scratch.transcript(&scratch.library(APP, FOURTH), Some(APP), "Mine too", 200);
    scratch.transcript(&scratch.library(APP, LATER), Some(APP), "Also mine", 100);
    scratch.transcript(&scratch.library(APP, LAST), Some(sibling), "Stray", 400);
    // The account's own folder under a name the library shows is hidden by it.
    scratch.transcript(&scratch.own(APP, FIRST), Some(APP), "Hidden", 100);

    let found = scratch.scan(&mut HostMemo::default());
    assert_eq!(sessions(&found), [THIRD, FOURTH, LATER]);
}

#[test]
fn a_session_found_twice_is_listed_once_as_its_newest_copy() {
    let scratch = Scratch::new();
    scratch.transcript(&scratch.library(APP, FIRST), Some(APP), "Library", 100);
    let notes = "/home/zoe/notes";
    scratch.transcript(
        &scratch.own(notes, &FIRST.to_ascii_uppercase()),
        Some(notes),
        "Own",
        200,
    );
    let found = scratch.scan(&mut HostMemo::default());
    assert_eq!(sessions(&found), [FIRST]);
    assert_eq!(found.found[0].prompt.as_deref(), Some("Own"));
}

#[test]
fn a_conversation_that_does_not_say_where_it_started_takes_its_neighbour_s_folder() {
    let scratch = Scratch::new();
    scratch.transcript(&scratch.library(APP, FIRST), Some(APP), "Has one", 100);
    scratch.transcript(&scratch.library(APP, SECOND), None, "Has none", 200);
    scratch.transcript(&scratch.own("/home/zoe/x", THIRD), None, "Alone", 300);
    let found = scratch.scan(&mut HostMemo::default());
    assert_eq!(sessions(&found), [SECOND, FIRST]);
    assert_eq!(found.found[0].cwd, APP);
}

#[test]
fn a_build_again_reads_only_what_changed() {
    let scratch = Scratch::new();
    let path = scratch.library(APP, FIRST);
    scratch.transcript(&path, Some(APP), "Fix the login", 100);
    let mut memo = HostMemo::default();
    let first = scratch.scan(&mut memo);
    assert_eq!(first.found[0].title, None);

    // Claude Code adds a title at the end.
    let mut file = fs::File::options().append(true).open(&path).unwrap();
    writeln!(file, r#"{{"type":"ai-title","aiTitle":"Login fix"}}"#).unwrap();
    drop(file);
    touch(&path, 200);
    let grown = scratch.scan(&mut memo);
    assert_eq!(grown.found[0].title.as_deref(), Some("Login fix"));
    assert_eq!(grown.found[0].updated_at.as_second(), 200);
    assert_eq!(grown.found[0].prompt.as_deref(), Some("Fix the login"));

    // Unchanged files are not read: one made unreadable in place is still listed as it was.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let before = fs::metadata(&path).unwrap().modified().unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o000)).unwrap();
        assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), before);
        let again = scratch.scan(&mut memo);
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        assert_eq!(again.found, grown.found);
    }

    fs::remove_file(&path).unwrap();
    assert!(scratch.scan(&mut memo).found.is_empty());
    assert!(memo.transcripts.is_empty(), "a gone file is forgotten");
}

#[test]
fn a_headless_conversation_taken_up_interactively_is_headless_no_more() {
    let scratch = Scratch::new();
    let path = scratch.library(APP, FIRST);
    let record = |entrypoint: &str, text: &str| {
        serde_json::json!({
            "type": "user",
            "entrypoint": entrypoint,
            "cwd": APP,
            "message": {"role": "user", "content": text}
        })
    };
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, format!("{}\n", record("sdk-cli", "Review the diff"))).unwrap();
    touch(&path, 100);
    let mut memo = HostMemo::default();
    assert!(scratch.scan(&mut memo).found[0].is_headless);

    let mut file = fs::File::options().append(true).open(&path).unwrap();
    writeln!(file, "{}", record("cli", "Now by hand")).unwrap();
    drop(file);
    touch(&path, 200);
    let grown = scratch.scan(&mut memo);
    assert!(!grown.found[0].is_headless);
    assert_eq!(grown.found[0].prompt.as_deref(), Some("Review the diff"));
}

#[test]
fn out_of_time_the_list_is_partial_and_keeps_what_it_had() {
    let scratch = Scratch::new();
    let path = scratch.library(APP, FIRST);
    scratch.transcript(&path, Some(APP), "Before", 100);
    let mut memo = HostMemo::default();
    let late = scan(&scratch.layout, &mut memo, Duration::ZERO);
    assert!(late.is_partial);
    assert!(late.found.is_empty());

    let read = scratch.scan(&mut memo);
    assert!(!read.is_partial);
    scratch.transcript(&path, Some(APP), "After", 200);
    let stale = scan(&scratch.layout, &mut memo, Duration::ZERO);
    assert!(stale.is_partial);
    assert_eq!(stale.found[0].prompt.as_deref(), Some("Before"));
    assert_eq!(
        scratch.scan(&mut memo).found[0].prompt.as_deref(),
        Some("After")
    );
}

#[test]
fn waiting_to_hear_what_changed_takes_nothing_from_the_time_to_read() {
    let scratch = Scratch::new();
    scratch.transcript(&scratch.library(APP, FIRST), Some(APP), "Fix it", 100);
    let budget = Duration::from_secs(30);
    let long_ago = Instant::now().checked_sub(2 * budget).unwrap();
    let (mut memo, changes) = (HostMemo::default(), FolderChanges::default());
    let list = scan_if_changed(&scratch.layout, &mut memo, &changes, budget, long_ago);
    assert!(!list.is_partial);
    assert_eq!(sessions(&list), [FIRST]);
}

#[cfg(unix)]
#[test]
fn an_unreadable_side_makes_the_list_partial() {
    use std::os::unix::fs::PermissionsExt;
    let scratch = Scratch::new();
    scratch.transcript(&scratch.library(APP, FIRST), Some(APP), "Kept", 100);
    let private = &scratch.layout.private;
    fs::set_permissions(private, fs::Permissions::from_mode(0o000)).unwrap();
    let found = scratch.scan(&mut HostMemo::default());
    fs::set_permissions(private, fs::Permissions::from_mode(0o700)).unwrap();
    assert!(found.is_partial);
    assert_eq!(sessions(&found), [FIRST]);

    let missing = Scratch::new();
    fs::remove_dir(&missing.layout.private).unwrap();
    assert!(!missing.scan(&mut HostMemo::default()).is_partial);
}

#[cfg(unix)]
#[test]
fn links_lead_nowhere() {
    use std::os::unix::fs::symlink;
    let scratch = Scratch::new();
    let elsewhere = scratch._directory.path().join("elsewhere");
    scratch.transcript(
        &elsewhere.join(format!("{FIRST}.jsonl")),
        Some(APP),
        "Not here",
        100,
    );
    // A project folder that is a link, on either side.
    symlink(&elsewhere, scratch.layout.library.join(project_key(APP))).unwrap();
    symlink(&elsewhere, scratch.layout.private.join("-home-zoe-notes")).unwrap();
    // A transcript that is a link, and one that is a pipe.
    let src = format!("{APP}/src");
    scratch.transcript(&scratch.library(&src, SECOND), Some(&src), "Mine", 200);
    symlink(
        elsewhere.join(format!("{FIRST}.jsonl")),
        scratch.library(&src, THIRD),
    )
    .unwrap();
    nix::unistd::mkfifo(
        &scratch.library(&src, FOURTH),
        nix::sys::stat::Mode::S_IRUSR | nix::sys::stat::Mode::S_IWUSR,
    )
    .unwrap();

    let found = scratch.scan(&mut HostMemo::default());
    assert_eq!(sessions(&found), [SECOND]);
    assert!(!found.is_partial);
}

#[cfg(unix)]
#[test]
fn a_folder_swapped_after_it_was_listed_is_not_read() {
    use std::os::unix::fs::symlink;
    let scratch = Scratch::new();
    let elsewhere = scratch._directory.path().join("elsewhere");
    let notes = "/home/zoe/notes";
    scratch.transcript(&scratch.own(notes, FIRST), Some(notes), "Mine", 100);
    scratch.transcript(
        &elsewhere.join(format!("{FIRST}.jsonl")),
        Some(notes),
        "Not here",
        100,
    );
    let project = scratch.layout.private.join(project_key(notes));
    let moved = scratch._directory.path().join("moved");

    let mut memo = HostMemo::default();
    let listed = list(&scratch.layout, &mut memo);
    fs::rename(&project, &moved).unwrap();
    symlink(&elsewhere, &project).unwrap();
    let swapped = read(&scratch.layout, &mut memo, listed, AMPLE);
    assert!(swapped.found.is_empty(), "{:?}", swapped.found);

    // Nor when another folder takes its name.
    fs::remove_file(&project).unwrap();
    fs::rename(&elsewhere, &project).unwrap();
    let listed = list(&scratch.layout, &mut memo);
    fs::rename(&project, &elsewhere).unwrap();
    fs::rename(&moved, &project).unwrap();
    assert!(
        read(&scratch.layout, &mut memo, listed, AMPLE)
            .found
            .is_empty()
    );
    assert_eq!(
        scratch.scan(&mut memo).found[0].prompt.as_deref(),
        Some("Mine")
    );
}

/// Builds the list as the daemon does every few seconds.
fn again(scratch: &Scratch, memo: &mut HostMemo, changes: &FolderChanges) -> HostScan {
    scan_if_changed(&scratch.layout, memo, changes, AMPLE, scratch.now)
}

/// Waits until the watch told of everything done in its folders so far, however late it is. It
/// tells of things in the order they were done, so once it told of a mark made now, nothing
/// older is still to come. Only that events were lost may follow the first mark: hence a second.
fn told_so_far(scratch: &Scratch, changes: &FolderChanges) {
    for side in [&scratch.layout.library, &scratch.layout.private] {
        if changes.is_watching(side) {
            told_of_a_mark(scratch, changes, side);
            told_of_a_mark(scratch, changes, side);
        }
    }
}

/// Makes marks in `side`, too deep to count as changes, until the watch told of one.
fn told_of_a_mark(scratch: &Scratch, changes: &FolderChanges, side: &Path) {
    let deep = side.join("marks/too/deep");
    fs::create_dir_all(&deep).unwrap();
    let marks = tempfile::tempdir_in(deep.canonicalize().unwrap()).unwrap();
    let started = Instant::now();
    let mut pause = Duration::from_millis(20);
    for mark in 0_u32.. {
        // A new one each time, as one may be lost.
        fs::write(marks.path().join(mark.to_string()), "").unwrap();
        std::thread::sleep(pause);
        // Asks for what the system still holds back.
        changes.mark(&[side], scratch.now);
        let told = changes.told();
        if told.iter().any(|(path, _)| path.starts_with(marks.path())) {
            return;
        }
        assert!(started.elapsed() < PATIENCE, "never told of {side:?}");
        pause = (pause * 2).min(Duration::from_secs(1));
    }
}

/// Builds the list once everything done so far was told: from here on only a new change makes a
/// build read.
fn settled(scratch: &Scratch, memo: &mut HostMemo, changes: &FolderChanges) -> HostScan {
    let sides: [&Path; 2] = [&scratch.layout.library, &scratch.layout.private];
    let started = Instant::now();
    // The first mark starts the watch, unless the system refuses for now.
    while changes.mark(&sides, scratch.now).is_none() {
        assert!(started.elapsed() < PATIENCE, "the folders are not watched");
        std::thread::sleep(Duration::from_millis(20));
    }
    told_so_far(scratch, changes);
    again(scratch, memo, changes)
}

/// How many of `builds`, made on a settled list, read the folders. When the system lost events
/// meanwhile, all of it is done again: a list is rightly read then.
fn reads_of(
    scratch: &Scratch,
    changes: &FolderChanges,
    mut builds: impl FnMut(&HostScan, &mut HostMemo),
) -> usize {
    let started = Instant::now();
    while started.elapsed() < PATIENCE {
        let mut memo = HostMemo::default();
        let earlier = changes.told().len();
        let first = settled(scratch, &mut memo, changes);
        let (reads, before) = (memo.reads, changes.told().len());
        builds(&first, &mut memo);
        let told = changes.told();
        if told[earlier..].iter().all(|(_, flags)| flags & LOST == 0) {
            // Seen when the test fails: what made a build read.
            eprintln!("told meanwhile: {:?}", &told[before..]);
            return memo.reads - reads;
        }
    }
    panic!("the system kept losing events");
}

/// The first build after the watch told of a change, which must show it, read and not reused.
fn shown(
    scratch: &Scratch,
    memo: &mut HostMemo,
    changes: &FolderChanges,
    is_shown: impl Fn(&HostScan) -> bool,
) -> HostScan {
    told_so_far(scratch, changes);
    let reads = memo.reads;
    let scan = again(scratch, memo, changes);
    assert!(is_shown(&scan), "not shown: {:?}", sessions(&scan));
    assert!(memo.reads > reads, "shown without reading");
    scan
}

fn has(scan: &HostScan, session: &str) -> bool {
    sessions(scan).contains(&session)
}

#[test]
#[cfg_attr(target_os = "linux", ignore = "macOS only: Linux watches no folder")]
fn a_list_built_again_while_nothing_changed_reads_nothing() {
    let scratch = Scratch::new();
    scratch.transcript(&scratch.library(APP, FIRST), Some(APP), "Fix it", 100);
    let notes = "/home/zoe/notes";
    scratch.transcript(&scratch.own(notes, SECOND), Some(notes), "Plan", 200);
    let changes = FolderChanges::default();
    let reads = reads_of(&scratch, &changes, |first, memo| {
        assert_eq!(sessions(first), [SECOND, FIRST]);
        for _ in 0..5 {
            assert_eq!(again(&scratch, memo, &changes).found, first.found);
        }
        // Nor does building the list change the folders: that would be told by now.
        told_so_far(&scratch, &changes);
        assert_eq!(again(&scratch, memo, &changes).found, first.found);
        let fresh = scratch.scan(&mut HostMemo::default());
        assert_eq!(first.found, fresh.found, "what a new read gives");
    });
    assert_eq!(reads, 0, "nothing was read");
}

#[test]
#[cfg_attr(target_os = "linux", ignore = "macOS only: Linux watches no folder")]
fn every_change_a_list_can_show_is_read_at_the_next_build() {
    let scratch = Scratch::new();
    let first = scratch.library(APP, FIRST);
    scratch.transcript(&first, Some(APP), "Fix the login", 100);
    let changes = FolderChanges::default();
    let mut memo = HostMemo::default();
    settled(&scratch, &mut memo, &changes);

    // A new conversation, one that grew a title, one renamed, one removed.
    let second = scratch.library(APP, SECOND);
    scratch.transcript(&second, Some(APP), "Tidy up", 200);
    shown(&scratch, &mut memo, &changes, |scan| has(scan, SECOND));
    let mut file = fs::File::options().append(true).open(&first).unwrap();
    writeln!(file, r#"{{"type":"ai-title","aiTitle":"Login fix"}}"#).unwrap();
    drop(file);
    let titled = shown(&scratch, &mut memo, &changes, |scan| {
        scan.found
            .iter()
            .any(|found| found.title.as_deref() == Some("Login fix"))
    });
    assert!(has(&titled, FIRST));
    touch(&first, 300);
    shown(&scratch, &mut memo, &changes, |scan| {
        scan.found[0].session == FIRST && scan.found[0].updated_at.as_second() == 300
    });
    let third = scratch.library(APP, THIRD);
    fs::rename(&second, &third).unwrap();
    shown(&scratch, &mut memo, &changes, |scan| {
        has(scan, THIRD) && !has(scan, SECOND)
    });
    fs::remove_file(&third).unwrap();
    shown(&scratch, &mut memo, &changes, |scan| !has(scan, THIRD));

    // A project folder that comes and goes, on either side.
    let src = format!("{APP}/src");
    scratch.transcript(&scratch.library(&src, FOURTH), Some(&src), "New", 400);
    shown(&scratch, &mut memo, &changes, |scan| has(scan, FOURTH));
    fs::remove_dir_all(scratch.library(&src, FOURTH).parent().unwrap()).unwrap();
    shown(&scratch, &mut memo, &changes, |scan| !has(scan, FOURTH));
    let notes = "/home/zoe/notes";
    scratch.transcript(&scratch.own(notes, LATER), Some(notes), "Own", 500);
    shown(&scratch, &mut memo, &changes, |scan| has(scan, LATER));
    fs::remove_dir_all(scratch.own(notes, LATER).parent().unwrap()).unwrap();
    let last = shown(&scratch, &mut memo, &changes, |scan| !has(scan, LATER));
    assert_eq!(sessions(&last), [FIRST]);
}

#[test]
#[cfg_attr(target_os = "linux", ignore = "macOS only: Linux watches no folder")]
fn a_change_the_daemon_made_is_read_before_the_system_tells_of_it() {
    let scratch = Scratch::new();
    scratch.transcript(&scratch.library(APP, FIRST), Some(APP), "Fix it", 100);
    let changes = FolderChanges::default();
    let reads = reads_of(&scratch, &changes, |_, memo| {
        changes.count_own();
        again(&scratch, memo, &changes);
        again(&scratch, memo, &changes);
    });
    assert_eq!(reads, 1, "only the next list reads the folders");
}

#[test]
#[cfg_attr(target_os = "linux", ignore = "macOS only: Linux watches no folder")]
fn changes_below_the_transcripts_read_nothing() {
    let scratch = Scratch::new();
    let first = scratch.library(APP, FIRST);
    scratch.transcript(&first, Some(APP), "Fix it", 100);
    let below = first.with_extension("");
    fs::create_dir_all(below.join("subagents")).unwrap();
    let changes = FolderChanges::default();
    let reads = reads_of(&scratch, &changes, |before, memo| {
        // A sub-agent's transcript and a tool's output, as Claude Code keeps them.
        fs::write(below.join("subagents/agent-1.jsonl"), "{}\n").unwrap();
        fs::create_dir_all(below.join("subagents/tool-results")).unwrap();
        fs::write(below.join("subagents/tool-results/out.txt"), "x").unwrap();
        told_so_far(&scratch, &changes);
        assert_eq!(again(&scratch, memo, &changes).found, before.found);
    });
    assert_eq!(reads, 0);
}

#[test]
fn a_list_whose_folders_cannot_be_watched_is_read_every_time() {
    let scratch = Scratch::new();
    scratch.transcript(&scratch.library(APP, FIRST), Some(APP), "Fix it", 100);
    let changes = FolderChanges::refusing();
    let mut memo = HostMemo::default();
    for _ in 0..3 {
        assert_eq!(sessions(&again(&scratch, &mut memo, &changes)), [FIRST]);
    }
    assert_eq!(memo.reads, 3);
}

#[test]
#[cfg_attr(target_os = "linux", ignore = "macOS only: Linux watches no folder")]
fn a_side_that_appears_is_read() {
    let scratch = Scratch::new();
    fs::remove_dir(&scratch.layout.private).unwrap();
    scratch.transcript(&scratch.library(APP, FIRST), Some(APP), "Fix it", 100);
    let changes = FolderChanges::default();
    let mut memo = HostMemo::default();
    settled(&scratch, &mut memo, &changes);
    let notes = "/home/zoe/notes";
    scratch.transcript(&scratch.own(notes, SECOND), Some(notes), "Own", 200);
    shown(&scratch, &mut memo, &changes, |scan| has(scan, SECOND));
}

#[test]
#[cfg_attr(target_os = "linux", ignore = "macOS only: Linux watches no folder")]
fn a_list_is_read_again_after_a_minute_whatever_the_watch_says() {
    let scratch = Scratch::new();
    scratch.transcript(&scratch.library(APP, FIRST), Some(APP), "Fix it", 100);
    let changes = FolderChanges::default();
    let later = scratch.now + REREAD_EVERY;
    let reads = reads_of(&scratch, &changes, |_, memo| {
        let reads = memo.reads;
        scan_if_changed(&scratch.layout, memo, &changes, AMPLE, later);
        assert_eq!(memo.reads, reads + 1);
        let soon = later + Duration::from_secs(1);
        scan_if_changed(&scratch.layout, memo, &changes, AMPLE, soon);
    });
    assert_eq!(reads, 1, "and reused from then on");
}

#[test]
#[cfg_attr(target_os = "linux", ignore = "macOS only: Linux watches no folder")]
fn a_list_left_short_or_read_with_new_rules_is_read_again() {
    let mut scratch = Scratch::new();
    scratch.transcript(&scratch.library(APP, FIRST), Some(APP), "Fix it", 100);
    let changes = FolderChanges::default();
    // Everything is told first, so no late event is what makes a build below read.
    settled(&scratch, &mut HostMemo::default(), &changes);
    let mut memo = HostMemo::default();
    let none = Duration::ZERO;
    let late = scan_if_changed(&scratch.layout, &mut memo, &changes, none, scratch.now);
    assert!(late.is_partial && late.found.is_empty(), "out of time");
    assert_eq!(sessions(&again(&scratch, &mut memo, &changes)), [FIRST]);
    assert_eq!(memo.reads, 2);

    scratch.layout.rules = Rules::new(vec![Folder::new("/Users/me/other", "/Users/me/other")]);
    assert!(again(&scratch, &mut memo, &changes).found.is_empty());
    assert_eq!(memo.reads, 3);
}

#[test]
#[cfg_attr(target_os = "linux", ignore = "macOS only: Linux watches no folder")]
fn a_list_cut_at_its_limit_is_reused() {
    let scratch = Scratch::new();
    let count = MAX_INDEXED_CONVERSATIONS as u64 + 1;
    for conversation in 0..count {
        let session = format!(
            "{:08x}-0000-4000-8000-{conversation:012x}",
            conversation / 100
        );
        let path = scratch.library(APP, &session);
        scratch.transcript(&path, Some(APP), "Hello", 1_700_000_000 + conversation);
    }
    let changes = FolderChanges::default();
    let reads = reads_of(&scratch, &changes, |cut, memo| {
        assert!(cut.is_partial);
        assert_eq!(cut.found.len(), MAX_INDEXED_CONVERSATIONS);
        assert!(again(&scratch, memo, &changes).is_partial);
    });
    assert_eq!(reads, 0);
}

/// What building the list again every 4 seconds costs while nothing changed, on a library the
/// size of a heavy Claude Code user's (125 project folders of 60 conversations): reading the
/// folders again, and asking their watch instead. A measurement, not a check:
/// `cargo test -p cm-daemon --release --lib warm_rescan_cost -- --ignored --nocapture`.
#[test]
#[ignore = "a measurement, not a check"]
fn warm_rescan_cost() {
    let scratch = Scratch::new();
    for folder in 0..125_u64 {
        let cwd = format!("{APP}/project-{folder}");
        for conversation in 0..60_u64 {
            let session = format!("{folder:08x}-0000-4000-8000-{conversation:012x}");
            let path = scratch.library(&cwd, &session);
            scratch.transcript(&path, Some(&cwd), "Hello", 1_700_000_000 + conversation);
        }
    }
    let mut memo = HostMemo::default();
    let first = std::time::Instant::now();
    let listed = scratch.scan(&mut memo).found.len();
    let first = first.elapsed();
    let rounds = 20;
    let started = std::time::Instant::now();
    for _ in 0..rounds {
        scratch.scan(&mut memo);
    }
    let read = started.elapsed();
    let changes = FolderChanges::default();
    settled(&scratch, &mut memo, &changes);
    let reads = memo.reads;
    let started = std::time::Instant::now();
    for _ in 0..rounds {
        again(&scratch, &mut memo, &changes);
    }
    let reused = started.elapsed();
    assert_eq!(memo.reads, reads);
    let each = |time: Duration| time.as_secs_f64() * 1000.0 / f64::from(rounds);
    eprintln!(
        "{listed} conversations listed; first build {:.0} ms, each read again {:.1} ms, each build while nothing changed {:.2} ms",
        first.as_secs_f64() * 1000.0,
        each(read),
        each(reused),
    );
}

/// A project folder on real disks, reached through a link: `work/app` is shared, and `link`
/// leads to `work`.
#[cfg(target_os = "macos")]
struct Linked {
    scratch: Scratch,
    base: PathBuf,
}

#[cfg(target_os = "macos")]
impl Linked {
    fn new() -> Self {
        let mut scratch = Scratch::new();
        let base = scratch._directory.path().canonicalize().unwrap();
        fs::create_dir_all(base.join("work/app/src")).unwrap();
        std::os::unix::fs::symlink(base.join("work"), base.join("link")).unwrap();
        let shared = base.join("work/app");
        let shared = shared.to_str().unwrap();
        scratch.layout.rules = Rules::new(vec![Folder::new(shared, shared)]);
        Self { scratch, base }
    }

    fn path(&self, at: &str) -> String {
        self.base.join(at).to_str().unwrap().to_owned()
    }

    /// In the library folder named after `named`, a conversation that started in `cwd`.
    fn started(&self, named: &str, cwd: &str, session: &str) {
        let record = self.scratch.library(&self.path(named), session);
        self.scratch
            .transcript(&record, Some(&self.path(cwd)), "Through a link", 100);
    }
}

#[cfg(target_os = "macos")]
#[test]
fn a_conversation_started_through_a_link_is_listed_in_the_folder_it_leads_to() {
    let linked = Linked::new();
    linked.started("work/app/src", "link/app/src", FIRST);
    let found = linked.scratch.scan(&mut HostMemo::default());
    assert_eq!(sessions(&found), [FIRST]);
    assert_eq!(found.found[0].cwd, linked.path("work/app/src"));

    // The account's own folder by that name stays, as the file server shows it.
    let own = linked.scratch.own(&linked.path("work/app/src"), SECOND);
    let cwd = linked.path("work/app/src");
    linked.scratch.transcript(&own, Some(&cwd), "Mine", 100);
    let found = linked.scratch.scan(&mut HostMemo::default());
    assert_eq!(sessions(&found), [SECOND]);
}

#[cfg(target_os = "macos")]
#[test]
fn a_conversation_on_a_disk_that_is_away_is_listed_once_it_is_back() {
    let linked = Linked::new();
    linked.started("work/app", "volume/app", FIRST);
    let mut memo = HostMemo::default();
    assert!(sessions(&linked.scratch.scan(&mut memo)).is_empty());
    std::os::unix::fs::symlink(linked.base.join("work"), linked.base.join("volume")).unwrap();
    assert_eq!(sessions(&linked.scratch.scan(&mut memo)), [FIRST]);
}
