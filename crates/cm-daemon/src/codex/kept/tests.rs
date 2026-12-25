use std::cell::Cell;
use std::collections::BTreeMap;
use std::convert::Infallible;

use cm_chat_proto::{ChatItem, ItemBody};
use pretty_assertions::assert_eq;

use super::*;

pub(super) const THREAD: &str = "01a2a5b0-1dad-7f70-a177-de70cc159190";
const OTHER: &str = "01a2a5b0-2222-7f70-a177-de70cc159190";

/// A turn in which `text` was answered.
pub(super) fn turn(id: &str, text: &str) -> ShownTurn {
    let answer = ItemBody::Assistant {
        text: text.to_owned(),
        text_total: None,
        is_streaming: false,
    };
    ShownTurn {
        ids: vec![id.to_owned()],
        is_running: false,
        is_broken_off: false,
        items: vec![ChatItem {
            id: format!("a-{id}"),
            order: 0,
            at: Timestamp::UNIX_EPOCH,
            fallback: None,
            body: answer,
        }],
        texts: BTreeMap::new(),
        packed: Vec::new(),
    }
}

pub(super) fn texts<'a>(turns: impl Iterator<Item = &'a ShownTurn>) -> Vec<&'a str> {
    let items = turns.flat_map(|turn| &turn.items);
    let texts = items.map(|item| match &item.body {
        ItemBody::Assistant { text, .. } => text.as_str(),
        other => panic!("{other:?}"),
    });
    texts.collect()
}

/// `thread`, last spoken in at second `at`, and as it was ever since.
pub(super) fn row(thread: &str, at: i64) -> Listed {
    let at = Timestamp::from_second(at).unwrap();
    let row = CodexThreadRecord {
        thread: thread.to_owned(),
        cwd: "/mnt/cm-host/c/Users/me/app".to_owned(),
        title: None,
        preview: Some("Tidy the readme".to_owned()),
        is_headless: false,
        is_archived: false,
        created_at: Timestamp::UNIX_EPOCH,
        updated_at: at,
    };
    Listed {
        row,
        changed_at: Some(at),
    }
}

/// The same, but that it changed at second `at` once more.
fn changed(one: &Listed, at: i64) -> Listed {
    Listed {
        changed_at: Timestamp::from_second(at).ok(),
        ..one.clone()
    }
}

/// What came after `after`.
fn since(after: Option<&str>, turns: &[(&str, &str)]) -> Since {
    Since {
        turns: turns.iter().map(|(id, text)| turn(id, text)).collect(),
        after: after.map(str::to_owned),
        ..Since::default()
    }
}

struct Given {
    account: tempfile::TempDir,
    copies: Copies,
}

impl Given {
    fn new() -> Self {
        let account = tempfile::tempdir().unwrap();
        let copies = Copies::new(account.path());
        Self { account, copies }
    }

    /// As after the daemon began anew.
    fn again(self) -> Self {
        let copies = Copies::new(self.account.path());
        Self { copies, ..self }
    }

    fn read_on(&self, row: &Listed, since: Since) {
        let read = self.copies.read_on(row, |_| Ok::<_, Infallible>(since));
        read.unwrap();
    }

    fn kept(&self, thread: &str) -> Option<KeptPast> {
        let kept = read(self.account.path(), thread);
        assert_eq!(
            standing(self.account.path(), thread).map(|copy| copy.until),
            kept.as_ref().map(|kept| kept.until),
        );
        kept
    }

    fn texts(&self, thread: &str) -> Vec<String> {
        let kept = self.kept(thread).map(|kept| kept.turns);
        let kept = kept.unwrap_or_default();
        texts(kept.iter()).into_iter().map(str::to_owned).collect()
    }

    fn files(&self) -> Vec<String> {
        let folder = std::fs::read_dir(self.account.path().join(FOLDER));
        let files = folder.into_iter().flatten().flatten();
        files
            .map(|file| file.file_name().into_string().unwrap())
            .collect()
    }
}

#[test]
fn one_is_read_on_from_where_its_copy_ends() {
    let given = Given::new();
    assert!(given.copies.is_due(&row(THREAD, 5)));
    let before = Timestamp::now();
    given.read_on(
        &row(THREAD, 5),
        since(None, &[("first", "one"), ("second", "two")]),
    );
    let kept = given.kept(THREAD).expect("a copy");
    assert!(kept.until >= before && !kept.is_cut);
    assert_eq!(kept.cwd, "/mnt/cm-host/c/Users/me/app");
    assert_eq!(kept.title.as_deref(), Some("Tidy the readme"));
    assert_eq!(texts(kept.turns.iter()), ["one", "two"]);

    let given = given.again();
    assert!(
        !given.copies.is_due(&row(THREAD, 5)),
        "nothing was said since"
    );
    let later = row(THREAD, 9);
    assert!(given.copies.is_due(&later));
    let read = given.copies.read_on(&later, |is_known| {
        assert!(is_known("first") && is_known("second") && !is_known("third"));
        Ok::<_, Infallible>(since(Some("second"), &[("third", "three")]))
    });
    read.unwrap();
    assert_eq!(given.texts(THREAD), ["one", "two", "three"]);
    assert!(!given.copies.is_due(&later));
}

#[test]
fn it_is_looked_at_again_until_its_turn_is_over() {
    let given = Given::new();
    let running = Since {
        is_running: true,
        ..since(None, &[("first", "one")])
    };
    given.read_on(&row(THREAD, 5), running);
    assert!(given.copies.is_due(&row(THREAD, 5)));
    let given = given.again();
    assert!(given.copies.is_due(&row(THREAD, 5)));
    given.read_on(&row(THREAD, 5), since(Some("first"), &[("second", "two")]));
    assert!(!given.copies.is_due(&row(THREAD, 5)));
    assert_eq!(given.texts(THREAD), ["one", "two"]);
}

#[test]
fn one_that_ran_in_a_terminal_is_read_again_once_it_is_done() {
    let given = Given::new();
    // Nobody tells of a turn there, and as long as it runs it reads as if it broke off.
    let begun = ShownTurn {
        is_broken_off: true,
        ..turn("second", "so far")
    };
    let so_far = Since {
        turns: vec![turn("first", "one"), begun],
        ..Since::default()
    };
    let one = row(THREAD, 5);
    given.read_on(&one, so_far);
    assert!(!given.copies.is_due(&one));
    // Which is told as a change, and not as something that was said.
    let given = given.again();
    let done = changed(&one, 9);
    assert!(given.copies.is_due(&done));
    let read = given.copies.read_on(&done, |is_known| {
        assert!(is_known("first") && !is_known("second"));
        Ok::<_, Infallible>(since(Some("first"), &[("second", "all of it")]))
    });
    read.unwrap();
    assert_eq!(given.texts(THREAD), ["one", "all of it"]);
    assert!(!given.copies.is_due(&done));
}

#[test]
fn what_came_later_in_the_same_second_is_not_missed() {
    let given = Given::new();
    let now = Timestamp::now().as_second();
    // The clock of Linux may be ahead of this one, too.
    for (thread, changed_at, is_due) in [(THREAD, now + 60, true), (OTHER, now - 5, false)] {
        let one = row(thread, changed_at);
        given.read_on(&one, since(None, &[("first", "one")]));
        assert_eq!(given.copies.is_due(&one), is_due, "{thread}");
    }
}

#[test]
fn one_that_codex_was_not_heard_to_tell_of_stays_as_it_is() {
    let given = Given::new();
    let unheard = Listed {
        changed_at: None,
        ..row(THREAD, 9)
    };
    assert!(given.copies.is_due(&unheard), "there is no copy yet");
    given.read_on(&unheard, since(None, &[("first", "one")]));
    assert!(!given.copies.is_due(&unheard));
    assert!(given.copies.is_due(&changed(&unheard, 10)));
}

#[test]
fn a_turn_that_goes_on_counts_from_when_it_began() {
    let given = Given::new();
    let began = Timestamp::from_second(7).unwrap();
    let running = |after: Option<&str>, turns: &[(&str, &str)]| Since {
        is_running: true,
        running_since: Some(began),
        ..since(after, turns)
    };
    given.read_on(&row(THREAD, 7), running(None, &[("first", "one")]));
    let bytes = given.copies.bytes(THREAD);
    // Each time that it asks for something it is told of anew.
    for _ in 0..3 {
        given.read_on(&row(THREAD, 7), running(Some("first"), &[]));
    }
    assert_eq!(given.copies.bytes(THREAD), bytes, "nothing new to write");
    assert_eq!(given.kept(THREAD).map(|kept| kept.until), Some(began));
    given.read_on(&row(THREAD, 7), since(Some("first"), &[("second", "two")]));
    let kept = given.kept(THREAD).expect("a copy");
    assert!(kept.until > began);
    assert_eq!(texts(kept.turns.iter()), ["one", "two"]);
}

#[test]
fn turns_that_are_no_more_go_from_its_copy_too() {
    let given = Given::new();
    let all = [("first", "one"), ("second", "two"), ("third", "three")];
    given.read_on(&row(THREAD, 5), since(None, &all));
    given.read_on(&row(THREAD, 6), since(Some("first"), &[("fourth", "four")]));
    assert_eq!(given.texts(THREAD), ["one", "four"]);
    given.read_on(&row(THREAD, 7), since(Some("first"), &[]));
    assert_eq!(given.texts(THREAD), ["one"]);
    given.read_on(&row(THREAD, 8), since(None, &[("fifth", "five")]));
    assert_eq!(given.texts(THREAD), ["five"]);
}

#[test]
fn a_history_that_reads_empty_takes_nothing_away() {
    let given = Given::new();
    given.read_on(&row(THREAD, 5), since(None, &[("first", "one")]));
    given.read_on(&row(THREAD, 6), Since::default());
    assert_eq!(given.texts(THREAD), ["one"]);
    assert!(!given.copies.is_due(&row(THREAD, 6)));
    // Of one that never had a turn there is nothing to keep.
    given.read_on(&row(OTHER, 6), Since::default());
    assert_eq!(given.kept(OTHER), None);
    assert!(!given.copies.is_due(&row(OTHER, 6)));
}

#[test]
fn one_that_gets_too_long_keeps_its_newest_turns() {
    let given = Given::new();
    let long = |mark: &str| mark.repeat(7 * 1024 * 1024);
    let turns = ["a", "b", "c", "d", "e"].map(|mark| turn(mark, &long(mark)));
    let marks =
        |given: &Given| -> String { given.texts(THREAD).iter().map(|text| &text[..1]).collect() };
    let four = Since {
        turns: turns[..4].to_vec(),
        ..Since::default()
    };
    given.read_on(&row(THREAD, 5), four);
    assert_eq!(marks(&given), "abcd");
    let one = Since {
        turns: turns[4..].to_vec(),
        after: Some("d".to_owned()),
        ..Since::default()
    };
    given.read_on(&row(THREAD, 6), one);
    assert_eq!(marks(&given), "cde");
    assert!(given.kept(THREAD).expect("a copy").is_cut);
    assert!(given.copies.bytes(THREAD) <= ROOM + 1024);
    // It is not whole again once there is room.
    given.read_on(&row(THREAD, 7), since(Some("e"), &[("f", "f")]));
    assert_eq!(marks(&given), "cdef");
    assert!(given.kept(THREAD).expect("a copy").is_cut);
}

#[test]
fn one_that_was_deleted_never_comes_back() {
    let given = Given::new();
    for thread in [THREAD, OTHER] {
        given.read_on(&row(thread, 5), since(None, &[("first", "one")]));
    }
    // While it was being read.
    let read = given.copies.read_on(&row(THREAD, 6), |_| {
        given.copies.delete(&THREAD.to_ascii_uppercase());
        Ok::<_, Infallible>(since(Some("first"), &[("second", "two")]))
    });
    read.unwrap();
    assert_eq!(given.files(), [format!("{OTHER}.jsonl")]);
    assert!(!given.copies.is_due(&row(THREAD, 7)));
    assert!(given.copies.is_due(&row(OTHER, 7)));
}

#[test]
fn all_go_with_the_records_of_an_account() {
    let given = Given::new();
    given.read_on(&row(THREAD, 5), since(None, &[("first", "one")]));
    given.copies.delete_all().unwrap();
    given.read_on(&row(THREAD, 6), since(None, &[("first", "one")]));
    assert!(!given.account.path().join(FOLDER).exists());
    assert!(!given.copies.is_due(&row(THREAD, 7)));
    given.copies.delete_all().unwrap();
}

#[test]
fn one_that_codex_lists_no_more_is_kept_for_a_while() {
    let given = Given::new();
    given.read_on(&row(THREAD, 5), since(None, &[("first", "one")]));
    let days = |days: i64| Timestamp::UNIX_EPOCH + SignedDuration::from_hours(24 * days);
    let settle = |given: &Given, listed: &[&str], now| {
        let listed = listed.iter().copied().collect();
        given.copies.settle_unlisted(&listed, now);
    };
    let is_unlisted = |given: &Given| {
        let copy = standing(given.account.path(), THREAD);
        copy.expect("a copy").is_unlisted
    };
    settle(&given, &[THREAD], days(100));
    assert!(!given.copies.is_due(&row(THREAD, 5)));
    assert!(!is_unlisted(&given));
    settle(&given, &[], days(200));
    let given = given.again();
    settle(&given, &[], days(229));
    assert_eq!(given.texts(THREAD), ["one"]);
    assert!(is_unlisted(&given));

    // It is there again: its time begins anew the next time that it is not.
    assert!(given.copies.is_due(&row(THREAD, 5)));
    given.read_on(&row(THREAD, 5), since(Some("first"), &[]));
    assert!(!is_unlisted(&given));
    settle(&given, &[], days(230));
    settle(&given, &[], days(259));
    assert_eq!(given.texts(THREAD), ["one"]);
    settle(&given, &[], days(260));
    assert_eq!(given.files(), Vec::<String>::new());
}

#[test]
fn one_that_codex_does_not_give_is_asked_for_again_once_more_is_said() {
    let given = Given::new();
    given.read_on(&row(THREAD, 5), since(None, &[("first", "one")]));
    let refused = given.copies.read_on(&row(THREAD, 6), |_| Err("no"));
    assert_eq!(refused, Err("no"));
    assert!(given.copies.is_due(&row(THREAD, 6)));
    given.copies.pass_over(&row(THREAD, 6));
    assert!(!given.copies.is_due(&row(THREAD, 6)));
    assert!(given.copies.is_due(&row(THREAD, 7)));
    assert_eq!(given.texts(THREAD), ["one"]);
    assert!(given.copies.bytes(THREAD) > 0);
}

#[test]
fn there_is_no_room_for_the_rest() {
    let given = Given::new();
    given.read_on(&row(THREAD, 5), since(None, &[("first", "one")]));
    given.copies.let_go(THREAD);
    given.copies.let_go(OTHER);
    assert_eq!((given.files(), given.copies.bytes(THREAD)), (Vec::new(), 0));
    // Once there is, it is kept again.
    assert!(given.copies.is_due(&row(THREAD, 5)));
}

#[test]
fn what_an_ended_daemon_left_half_written_goes() {
    let given = Given::new();
    given.read_on(&row(THREAD, 5), since(None, &[("first", "one")]));
    let folder = given.account.path().join(FOLDER);
    std::fs::write(folder.join(format!("{}x1", file::STAGED)), "half").unwrap();
    std::fs::write(folder.join(format!("{OTHER}.jsonl")), "{\"copy\":").unwrap();
    std::fs::write(folder.join("notes.txt"), "somebody's").unwrap();
    let given = given.again();
    assert!(!given.copies.is_due(&row(THREAD, 5)));
    assert!(given.copies.is_due(&row(OTHER, 5)));
    let mut files = given.files();
    files.sort();
    let mut expected = [THREAD, OTHER]
        .map(|thread| format!("{thread}.jsonl"))
        .to_vec();
    expected.push("notes.txt".to_owned());
    expected.sort();
    assert_eq!(files, expected);
    given.read_on(&row(OTHER, 5), since(None, &[("first", "two")]));
    assert_eq!(given.texts(OTHER), ["two"]);
}

#[test]
fn an_account_that_is_gone_is_not_made_again() {
    let given = Given::new();
    let account = given.account.path().join("gone");
    let copies = Copies::new(&account);
    let read = copies.read_on(&row(THREAD, 5), |_| {
        Ok::<_, Infallible>(since(None, &[("first", "one")]))
    });
    read.unwrap();
    assert!(!account.exists());
    // Nor is it asked for all over again each time they are listed.
    assert!(!copies.is_due(&row(THREAD, 5)));
}

#[test]
fn only_what_a_conversation_is_called_names_a_file() {
    let given = Given::new();
    let asked = Cell::new(false);
    let read = given.copies.read_on(&row("../../notes", 5), |_| {
        asked.set(true);
        Ok::<_, Infallible>(Since::default())
    });
    read.unwrap();
    assert!(!asked.get());
    assert_eq!(super::read(given.account.path(), "../../notes"), None);
}
