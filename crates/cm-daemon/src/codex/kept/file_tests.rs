use pretty_assertions::assert_eq;

use super::super::tests::{THREAD, texts, turn};
use super::*;

fn mark(at: i64) -> Mark {
    Mark {
        at: Timestamp::from_second(at).unwrap(),
        changed_at: Timestamp::from_second(at - 5).unwrap(),
        is_running: false,
        cwd: "/Users/me/app".to_owned(),
        title: Some("Tidy the readme".to_owned()),
        unlisted_at: None,
    }
}

fn lines(turns: &[ShownTurn]) -> Vec<Vec<u8>> {
    turns.iter().map(|turn| line(turn).unwrap()).collect()
}

/// A file with the turns `first` and `second`.
fn two(folder: &Path) -> std::path::PathBuf {
    let path = folder.join("copy.jsonl");
    let turns = lines(&[turn("first", "one"), turn("second", "two")]);
    replace(&path, Begin::new(THREAD, false), 0..0, &turns, &mark(10)).unwrap();
    path
}

fn read_again(path: &Path) -> Found<ShownTurn> {
    read(path, THREAD).unwrap().expect("a copy")
}

#[test]
fn what_was_written_is_read_again() {
    let folder = tempfile::tempdir().unwrap();
    let path = two(folder.path());
    let found = read_again(&path);
    assert_eq!(
        texts(found.turns.iter().map(|(turn, _)| turn)),
        ["one", "two"]
    );
    assert_eq!((found.is_cut, &found.mark), (false, &mark(10)));

    let third = lines(&[turn("third", "three")]);
    let length = append(&path, found.end, &third, &mark(20)).unwrap();
    let found = read_again(&path);
    let turns = found.turns.iter().map(|(turn, _)| turn);
    assert_eq!(texts(turns), ["one", "two", "three"]);
    assert_eq!((found.mark, found.end), (mark(20), length));
    assert_eq!(mark_of(&path, THREAD).unwrap(), Some((mark(20), length)));

    let ids: Found<Ids> = read(&path, THREAD).unwrap().expect("a copy");
    let ids: Vec<_> = ids
        .turns
        .into_iter()
        .flat_map(|(turn, _)| turn.ids)
        .collect();
    assert_eq!(ids, ["first", "second", "third"]);
}

#[test]
fn only_the_newest_turn_may_still_change_and_only_without_an_end() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("copy.jsonl");
    let settled = |ends: [bool; 2], is_running: bool| {
        let turns = ["first", "second"].into_iter().zip(ends);
        let turns = turns.map(|(id, has_end)| ShownTurn {
            is_broken_off: !has_end,
            ..turn(id, "words")
        });
        let turns: Vec<ShownTurn> = turns.collect();
        let mark = Mark {
            is_running,
            ..mark(10)
        };
        let begin = Begin::new(THREAD, false);
        replace(&path, begin, 0..0, &lines(&turns), &mark).unwrap();
        let found: Found<Ids> = read(&path, THREAD).unwrap().expect("a copy");
        let mut ids: Vec<_> = found.settled().into_iter().map(str::to_owned).collect();
        ids.sort();
        ids
    };
    assert_eq!(settled([true, true], false), ["first", "second"]);
    assert_eq!(settled([false, true], false), ["first", "second"]);
    assert_eq!(settled([true, false], false), ["first"]);
    // Another one ran by then.
    assert_eq!(settled([true, false], true), ["first", "second"]);
}

#[test]
fn a_writing_that_broke_off_counts_for_nothing() {
    let folder = tempfile::tempdir().unwrap();
    let path = two(folder.path());
    let end = read_again(&path).end;
    let new = lines(&[turn("third", "three"), turn("fourth", "four")]);
    let length = append(&path, end, &new, &mark(20)).unwrap();
    let whole = std::fs::read(&path).unwrap();
    for cut in end + 1..length {
        std::fs::write(&path, &whole[..cut as usize]).unwrap();
        let found = read_again(&path);
        assert_eq!(
            (found.turns.len(), found.mark, found.end),
            (2, mark(10), end)
        );
        assert_eq!(mark_of(&path, THREAD).unwrap(), None, "cut at {cut}");
    }
    // The next one goes where that one began.
    append(&path, end, &new, &mark(30)).unwrap();
    let found = read_again(&path);
    assert_eq!(
        (found.turns.len(), found.mark, found.end),
        (4, mark(30), length)
    );
}

#[test]
fn it_is_made_anew_with_what_still_holds_of_it() {
    let folder = tempfile::tempdir().unwrap();
    let path = two(folder.path());
    let second = read_again(&path).turns[1].1.clone();
    let third = lines(&[turn("third", "three")]);
    let length = replace(&path, Begin::new(THREAD, true), second, &third, &mark(20)).unwrap();
    let found = read_again(&path);
    let turns = found.turns.iter().map(|(turn, _)| turn);
    assert_eq!(texts(turns), ["two", "three"]);
    assert_eq!(
        (found.is_cut, found.mark, found.end),
        (true, mark(20), length)
    );
    let left = std::fs::read_dir(folder.path()).unwrap().count();
    assert_eq!(left, 1, "nothing stays beside it");
}

#[test]
fn a_file_of_something_else_is_none() {
    let folder = tempfile::tempdir().unwrap();
    let path = two(folder.path());
    let is_none = |path: &Path, thread: &str| {
        let is_read = read::<ShownTurn>(path, thread).unwrap().is_some();
        let is_known = mark_of(path, thread).unwrap().is_some();
        assert_eq!(is_read, is_known);
        !is_read
    };
    assert!(!is_none(&path, THREAD));
    assert!(is_none(&path, "01a2a5b0-4016-7221-96b7-9577f6835ccf"));
    assert!(is_none(&folder.path().join("nowhere.jsonl"), THREAD));

    let written = std::fs::read_to_string(&path).unwrap();
    let later = written.replacen("\"format\":1", "\"format\":2", 1);
    let headless = written.split_once('\n').unwrap().1;
    for other in ["", "\n", "words", &later, headless] {
        std::fs::write(&path, other).unwrap();
        assert!(is_none(&path, THREAD), "{other:.40}");
    }
}

#[cfg(unix)]
#[test]
fn a_link_in_its_place_is_not_followed() {
    let folder = tempfile::tempdir().unwrap();
    let path = two(folder.path());
    let link = folder.path().join("link.jsonl");
    std::os::unix::fs::symlink(&path, &link).unwrap();
    assert!(read::<ShownTurn>(&link, THREAD).is_err());
    assert!(mark_of(&link, THREAD).is_err());
}
