use cm_conversations::{Launch, PromptTitle, Titles, Transcript, TranscriptScan};

use super::*;

const FIRST: &str = "0b7c6f2e-8d1a-4c3b-9e5f-1a2b3c4d5e6f";
const SECOND: &str = "1c8d7a3f-9e2b-4d4c-8f60-2b3c4d5e6f70";
const THIRD: &str = "2d9e8b40-af3c-4e5d-9071-3c4d5e6f7081";

fn file(session: &str, project: &str, mtime_ms: i64) -> TranscriptFile {
    TranscriptFile {
        session: session.into(),
        project: project.into(),
        mtime_ms,
        size: 10,
    }
}

fn read(session: &str, project: &str, mtime_ms: i64, cwd: Option<&str>) -> ListedTranscript {
    ran(session, project, mtime_ms, cwd, Launch::Interactive)
}

fn ran(
    session: &str,
    project: &str,
    mtime_ms: i64,
    cwd: Option<&str>,
    launch: Launch,
) -> ListedTranscript {
    ListedTranscript::Read {
        file: file(session, project, mtime_ms),
        transcript: Transcript {
            cwd: cwd.map(str::to_owned),
            created_at: None,
            prompt: Some(PromptTitle {
                title: Some(format!("in {project}")),
                is_paste_only: false,
            }),
            titles: Titles::default(),
            launch,
        },
    }
}

fn listing(transcripts: Vec<ListedTranscript>, is_partial: bool) -> Option<TranscriptListing> {
    Some(TranscriptListing {
        transcripts,
        is_partial,
    })
}

fn sessions(saved: &Saved) -> Vec<&str> {
    saved
        .conversations
        .iter()
        .map(|found| found.session.as_str())
        .collect()
}

fn known_sessions(state: &GuestState) -> Vec<String> {
    let mut known: Vec<String> = state
        .start()
        .into_iter()
        .map(|known| known.session)
        .collect();
    known.sort();
    known
}

fn saved_sessions(folder: &Path) -> Vec<String> {
    load(&saved_path(folder))
        .unwrap()
        .conversations
        .into_iter()
        .map(|found| found.session)
        .collect()
}

#[test]
fn a_listing_goes_on_from_what_was_known() {
    let folder = tempfile::tempdir().unwrap();
    let folder = folder.path();
    let state = GuestState::default();
    assert!(state.answer(folder, true).is_none(), "nothing yet");
    assert!(!state.was_tried_within(Duration::from_secs(10)));

    state.start();
    state.answered(
        listing(
            vec![
                read(FIRST, "-a", 2000, Some("/a")),
                read(SECOND, "-a", 1000, None),
                read(THIRD, "-b", 500, None),
            ],
            false,
        ),
        Timestamp::from_second(9).unwrap(),
        folder,
    );
    let (first, is_live) = state.answer(folder, true).unwrap();
    assert!(is_live);
    assert_eq!(
        sessions(&first),
        [FIRST, SECOND],
        "one without a folder is left out"
    );
    assert_eq!(first.conversations[1].cwd, "/a");
    assert!(state.was_tried_within(Duration::from_secs(10)));
    assert_eq!(known_sessions(&state), [FIRST, SECOND, THIRD]);

    // Unchanged ones are only named; one that went is gone.
    state.answered(
        listing(
            vec![
                ListedTranscript::Same {
                    session: FIRST.into(),
                },
                ListedTranscript::Same {
                    session: SECOND.into(),
                },
            ],
            false,
        ),
        Timestamp::from_second(19).unwrap(),
        folder,
    );
    let (answer, is_live) = state.answer(folder, true).unwrap();
    assert!(is_live);
    assert_eq!(sessions(&answer), [FIRST, SECOND]);
    assert_eq!(answer.read_at, Timestamp::from_second(19).unwrap());

    // A transcript not read this time stays as it was; a failed try is not live.
    state.start();
    state.answered(
        listing(
            vec![ListedTranscript::Unread {
                file: file(FIRST, "-a", 3000),
            }],
            true,
        ),
        Timestamp::from_second(29).unwrap(),
        folder,
    );
    let (unread, _) = state.answer(folder, true).unwrap();
    assert_eq!(sessions(&unread), [FIRST]);
    assert!(unread.is_partial);
    state.answered(None, Timestamp::now(), folder);
    let (answer, is_live) = state.answer(folder, true).unwrap();
    assert!(!is_live);
    assert_eq!(sessions(&answer), [FIRST]);
    assert!(!state.answer(folder, false).unwrap().1, "stopped");
}

#[test]
fn the_saved_list_is_served_until_linux_answers() {
    let folder = tempfile::tempdir().unwrap();
    let path = saved_path(folder.path());
    let state = GuestState::default();
    state.start();
    state.answered(
        listing(vec![read(FIRST, "-a", 2000, Some("/a"))], false),
        Timestamp::from_second(9).unwrap(),
        folder.path(),
    );
    assert!(state.keep(folder.path()).unwrap());
    let (saved, _) = state.answer(folder.path(), true).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    let restarted = GuestState::default();
    let (answer, is_live) = restarted.answer(folder.path(), false).unwrap();
    assert!(!is_live);
    assert_eq!(answer, saved);

    // What a list could not hold is dropped from a saved one.
    let mut damaged = saved.clone();
    damaged.conversations.push(Found {
        session: "../../etc/passwd".into(),
        ..saved.conversations[0].clone()
    });
    fs::write(&path, serde_json::to_vec(&damaged).unwrap()).unwrap();
    assert_eq!(load(&path).unwrap(), saved);
    fs::write(&path, b"{not json").unwrap();
    assert_eq!(load(&path), None);
    assert_eq!(load(&folder.path().join("missing.json")), None);
}

#[test]
fn all_of_them_deleted_none_is_known_or_saved_and_one_listed_meanwhile_stays_out() {
    let folder = tempfile::tempdir().unwrap();
    let folder = folder.path();
    let state = GuestState::default();
    assert!(state.forget_all(folder).unwrap().is_empty(), "never listed");
    let both = || {
        listing(
            vec![
                read(FIRST, "-a", 2000, Some("/a")),
                read(SECOND, "-a", 1000, None),
            ],
            false,
        )
    };
    state.start();
    state.answered(both(), Timestamp::from_second(9).unwrap(), folder);
    assert!(state.keep(folder).unwrap());

    // After a restart they are known from the saved list alone.
    let restarted = GuestState::default();
    let gone = restarted.forget_all(folder).unwrap();
    assert_eq!(gone, HashSet::from([FIRST, SECOND].map(str::to_owned)));
    assert!(!saved_path(folder).exists());
    assert!(restarted.answer(folder, false).is_none());

    // Linux began to list them before they went.
    state.start();
    let gone = state.forget_all(folder).unwrap();
    assert_eq!(gone, HashSet::from([FIRST, SECOND].map(str::to_owned)));
    state.answered(both(), Timestamp::from_second(19).unwrap(), folder);
    let (answer, _) = state.answer(folder, true).unwrap();
    assert!(sessions(&answer).is_empty(), "{answer:?}");
}

#[test]
fn a_saved_list_that_left_out_a_conversation_of_commands_gets_it_back() {
    let folder = tempfile::tempdir().unwrap();
    let folder = folder.path();
    let older = GuestState::default();
    older.start();
    older.answered(
        listing(vec![read(FIRST, "-a", 2000, Some("/a"))], false),
        Timestamp::from_second(9).unwrap(),
        folder,
    );
    assert!(older.keep(folder).unwrap());
    assert_eq!(saved_sessions(folder), [FIRST]);

    // Nothing is known after a start, so Linux reads the unchanged transcript again.
    let state = GuestState::default();
    assert!(state.answer(folder, true).is_some());
    assert!(known_sessions(&state).is_empty());
    let records = [
        serde_json::json!({"type": "user", "cwd": "/a", "message": {
            "content": "<command-name>/code-review</command-name>"}}),
        serde_json::json!({"type": "assistant", "message": {
            "content": [{"type": "text", "text": "Two things."}]}}),
    ]
    .map(|record| format!("{record}\n"))
    .concat();
    let len = records.len() as u64;
    let scan = TranscriptScan::read(&mut std::io::Cursor::new(records), len).unwrap();
    state.answered(
        listing(
            vec![
                read(FIRST, "-a", 2000, Some("/a")),
                ListedTranscript::Read {
                    file: file(SECOND, "-a", 1000),
                    transcript: scan.transcript,
                },
            ],
            false,
        ),
        Timestamp::from_second(19).unwrap(),
        folder,
    );
    let (answer, _) = state.answer(folder, true).unwrap();
    assert_eq!(sessions(&answer), [FIRST, SECOND]);
    assert_eq!(
        answer.conversations[1].prompt.as_deref(),
        Some("/code-review")
    );
    assert!(state.keep(folder).unwrap());
    assert_eq!(saved_sessions(folder), [FIRST, SECOND]);
}

#[test]
fn a_conversation_that_ran_headless_says_so_and_older_saved_lists_still_load() {
    let folder = tempfile::tempdir().unwrap();
    let folder = folder.path();
    let state = GuestState::default();
    state.start();
    state.answered(
        listing(
            vec![
                ran(FIRST, "-a", 2000, Some("/a"), Launch::Headless),
                read(SECOND, "-a", 1000, Some("/a")),
            ],
            false,
        ),
        Timestamp::from_second(9).unwrap(),
        folder,
    );
    let (answer, _) = state.answer(folder, true).unwrap();
    let flags: Vec<bool> = answer
        .conversations
        .iter()
        .map(|found| found.is_headless)
        .collect();
    assert_eq!(flags, [true, false]);
    assert!(state.keep(folder).unwrap());
    assert_eq!(load(&saved_path(folder)).unwrap(), answer);

    // Written before the flag was: none ran headless as far as it says.
    let mut older: serde_json::Value =
        serde_json::from_slice(&fs::read(saved_path(folder)).unwrap()).unwrap();
    for conversation in older["conversations"].as_array_mut().unwrap() {
        assert!(
            conversation
                .as_object_mut()
                .unwrap()
                .remove("isHeadless")
                .is_some()
        );
    }
    fs::write(saved_path(folder), older.to_string()).unwrap();
    let loaded = load(&saved_path(folder)).unwrap();
    assert_eq!(sessions(&loaded), [FIRST, SECOND]);
    assert!(loaded.conversations.iter().all(|found| !found.is_headless));
}

#[test]
fn the_saved_list_is_written_only_when_it_changed() {
    let folder = tempfile::tempdir().unwrap();
    let folder = folder.path();
    let path = saved_path(folder);
    let same = || listing(vec![read(FIRST, "-a", 2000, Some("/a"))], false);
    let state = GuestState::default();
    state.start();
    state.answered(same(), Timestamp::from_second(9).unwrap(), folder);
    assert!(state.keep(folder).unwrap(), "the first list is written");
    let written = fs::read(&path).unwrap();

    // Read again with nothing new: only when it was read differs, and that is not written.
    state.start();
    state.answered(same(), Timestamp::from_second(19).unwrap(), folder);
    assert!(!state.keep(folder).unwrap());
    assert_eq!(fs::read(&path).unwrap(), written);
    assert_eq!(
        state.answer(folder, true).unwrap().0.read_at,
        Timestamp::from_second(19).unwrap(),
        "the list served says when Linux last answered"
    );

    // Nor after a restart, when the same list comes again.
    let restarted = GuestState::default();
    restarted.start();
    restarted.answered(same(), Timestamp::from_second(29).unwrap(), folder);
    assert!(!restarted.keep(folder).unwrap());
    assert_eq!(fs::read(&path).unwrap(), written);

    // A change is written, and so is a list the file does not have because a write failed.
    restarted.start();
    restarted.answered(
        listing(vec![read(FIRST, "-a", 3000, Some("/a"))], false),
        Timestamp::from_second(39).unwrap(),
        folder,
    );
    assert!(restarted.keep(Path::new("/nonexistent/cm-test")).is_err());
    assert!(restarted.keep(folder).unwrap());
    assert_ne!(fs::read(&path).unwrap(), written);
    assert!(!restarted.keep(folder).unwrap());
}

#[test]
fn a_deleted_conversation_does_not_come_back() {
    let folder = tempfile::tempdir().unwrap();
    let folder = folder.path();
    let state = GuestState::default();
    state.start();
    state.answered(
        listing(
            vec![
                read(FIRST, "-a", 3000, Some("/a")),
                read(SECOND, "-a", 2000, Some("/a")),
                read(THIRD, "-a", 1000, Some("/a")),
            ],
            false,
        ),
        Timestamp::from_second(9).unwrap(),
        folder,
    );
    state.keep(folder).unwrap();

    assert!(state.forget(FIRST, folder));
    assert!(!state.forget(FIRST, folder), "already gone");
    assert!(state.keep(folder).unwrap());
    assert_eq!(saved_sessions(folder), [SECOND, THIRD]);
    assert_eq!(
        sessions(&state.answer(folder, true).unwrap().0),
        [SECOND, THIRD]
    );
    assert_eq!(known_sessions(&state), [SECOND, THIRD]);

    // A listing that began before a delete lands after it, with what it saw then.
    state.start();
    assert!(state.forget(SECOND, folder));
    state.answered(
        listing(
            vec![
                read(SECOND, "-a", 2500, Some("/a")),
                ListedTranscript::Same {
                    session: THIRD.into(),
                },
            ],
            false,
        ),
        Timestamp::from_second(19).unwrap(),
        folder,
    );
    assert_eq!(sessions(&state.answer(folder, true).unwrap().0), [THIRD]);
    state.keep(folder).unwrap();
    assert_eq!(saved_sessions(folder), [THIRD]);

    // One that began after it sees what is there.
    state.start();
    state.answered(
        listing(vec![read(SECOND, "-a", 2500, Some("/a"))], false),
        Timestamp::from_second(29).unwrap(),
        folder,
    );
    assert_eq!(sessions(&state.answer(folder, true).unwrap().0), [SECOND]);

    // A delete while the daemon had not read the saved list yet still reaches the file.
    let restarted = GuestState::default();
    state.keep(folder).unwrap();
    assert!(restarted.forget(SECOND, folder));
    assert!(restarted.keep(folder).unwrap());
    assert!(saved_sessions(folder).is_empty());
}
