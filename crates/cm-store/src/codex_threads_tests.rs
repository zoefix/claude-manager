use pretty_assertions::assert_eq;

use super::CodexThreadsChange::{Nothing, Rows, Times, Titles};
use super::*;
use crate::engines::tests::account;

const FIRST: &str = "01a2a27a-e147-7863-b5d1-9c1962e8cee8";
const SECOND: &str = "01a2a27a-e2d7-7c91-8af3-68f05c719ae6";
const THIRD: &str = "01a2a27a-e66e-7281-9b57-fb69d0b40274";

fn with_codex(store: &mut Store) -> InstanceId {
    let id = account(store).id;
    store
        .set_has_codex(id, true, Timestamp::UNIX_EPOCH)
        .unwrap()
        .id
}

fn at(seconds: i64) -> Timestamp {
    Timestamp::from_second(seconds).unwrap()
}

fn thread(id: &str, seconds: i64) -> CodexThreadRecord {
    CodexThreadRecord {
        thread: id.to_owned(),
        cwd: "/Users/me/app".to_owned(),
        title: None,
        preview: Some("Fix the tests".to_owned()),
        is_headless: false,
        is_archived: false,
        created_at: at(1),
        updated_at: at(seconds),
    }
}

fn archived(thread: CodexThreadRecord) -> CodexThreadRecord {
    CodexThreadRecord {
        is_archived: true,
        ..thread
    }
}

fn ids(store: &Store, instance: InstanceId) -> Vec<String> {
    let threads = store.codex_threads(instance).unwrap();
    threads.into_iter().map(|thread| thread.thread).collect()
}

#[test]
fn what_codex_lists_is_all_there_is() {
    let mut store = Store::open_in_memory().unwrap();
    let id = with_codex(&mut store);
    let all = [
        thread(FIRST, 3),
        CodexThreadRecord {
            title: Some("Release".to_owned()),
            preview: None,
            is_headless: true,
            ..thread(SECOND, 9)
        },
        archived(thread(THIRD, 5)),
    ];
    assert_eq!(store.save_codex_threads(id, None, &all).unwrap(), Rows);
    for one in &all {
        let found = store.codex_thread(id, &one.thread).unwrap();
        assert_eq!(found.as_ref(), Some(one));
    }
    let another = InstanceId::generate();
    assert_eq!(store.codex_thread(another, FIRST).unwrap(), None);
    let [first, second, third] = all.clone();
    assert_eq!(
        store.codex_threads(id).unwrap(),
        [second.clone(), third, first],
        "the last spoken in first"
    );
    assert_eq!(store.save_codex_threads(id, None, &all).unwrap(), Nothing);
    assert_eq!(store.save_codex_threads(id, None, &[second]).unwrap(), Rows);
    assert_eq!(ids(&store, id), [SECOND]);
    assert_eq!(store.save_codex_threads(id, None, &[]).unwrap(), Rows);
    assert_eq!(ids(&store, id), Vec::<String>::new());
    assert_eq!(store.codex_thread(id, SECOND).unwrap(), None);
}

#[test]
fn of_some_only_those_change() {
    let mut store = Store::open_in_memory().unwrap();
    let id = with_codex(&mut store);
    let both = [thread(FIRST, 3), thread(SECOND, 9)];
    store.save_codex_threads(id, None, &both).unwrap();
    let ask = |store: &mut Store, asked: &[&str], found: &[CodexThreadRecord]| {
        let asked: Vec<String> = asked.iter().map(|id| (*id).to_owned()).collect();
        store.save_codex_threads(id, Some(&asked), found).unwrap()
    };
    assert_eq!(ask(&mut store, &[THIRD], &[thread(THIRD, 1)]), Rows);
    assert_eq!(ids(&store, id), [SECOND, FIRST, THIRD]);
    assert_eq!(ask(&mut store, &[FIRST], &[thread(FIRST, 10)]), Times);
    assert_eq!(ids(&store, id), [FIRST, SECOND, THIRD]);
    // One it has no more, and one nobody ever knew.
    let unknown = "01a2a349-c3c7-78f2-82f0-ce4f381b2391";
    assert_eq!(ask(&mut store, &[SECOND, unknown], &[]), Rows);
    assert_eq!(ids(&store, id), [FIRST, THIRD]);
    assert_eq!(ask(&mut store, &[unknown], &[]), Nothing);
    assert_eq!(ask(&mut store, &[], &[]), Nothing);
    assert!(store.forget_codex_thread(id, FIRST).unwrap());
    assert!(!store.forget_codex_thread(id, FIRST).unwrap());
    assert_eq!(ids(&store, id), [THIRD]);
}

#[test]
fn only_a_later_time_is_no_other_row() {
    let mut store = Store::open_in_memory().unwrap();
    let id = with_codex(&mut store);
    let before = thread(FIRST, 3);
    let save = |store: &mut Store, now: &CodexThreadRecord| {
        store
            .save_codex_threads(id, None, std::slice::from_ref(&before))
            .unwrap();
        store
            .save_codex_threads(id, None, std::slice::from_ref(now))
            .unwrap()
    };
    let mut later = before.clone();
    later.updated_at = at(4);
    assert_eq!(save(&mut store, &later), Times);
    // Codex counts in seconds, and the database in milliseconds.
    let mut same = before.clone();
    same.updated_at = "1970-01-01T00:00:03.0004Z".parse().unwrap();
    assert_eq!(save(&mut store, &same), Nothing);
    let mut named = later.clone();
    named.title = Some("Release".to_owned());
    let mut moved = before.clone();
    moved.cwd = "/Users/me/site".to_owned();
    for other in [named, moved, archived(before.clone())] {
        assert_eq!(save(&mut store, &other), Rows, "{other:?}");
    }
}

#[test]
fn one_that_somebody_took_up_never_reads_as_headless_again() {
    let mut store = Store::open_in_memory().unwrap();
    let id = with_codex(&mut store);
    let ran = |is_headless| {
        let listed = thread(FIRST, 3);
        [CodexThreadRecord {
            is_headless,
            ..listed
        }]
    };
    for (codex_says, expected) in [(true, Rows), (false, Rows), (true, Nothing)] {
        let change = store.save_codex_threads(id, None, &ran(codex_says));
        assert_eq!(change.unwrap(), expected);
    }
    assert!(!store.codex_threads(id).unwrap()[0].is_headless);
}

fn titled(title: &str) -> CodexThreadRecord {
    CodexThreadRecord {
        title: Some(title.to_owned()),
        ..thread(FIRST, 3)
    }
}

/// What the person calls FIRST here.
fn given(store: &Store, instance: InstanceId) -> Option<String> {
    let labels = store.conversation_labels(instance).unwrap();
    let label = labels.into_iter().find(|label| label.session == FIRST);
    label?.title
}

#[test]
fn codex_is_told_each_title_until_it_has_it() {
    let mut store = Store::open_in_memory().unwrap();
    let id = with_codex(&mut store);
    let rename = |store: &mut Store, thread: &str, title: &str| {
        store
            .set_conversation_title(id, thread, Some(title), Timestamp::UNIX_EPOCH)
            .unwrap();
    };
    let to_tell = |store: &Store| store.codex_titles_to_tell(id).unwrap();
    let is = |thread: &str, title: &str| (thread.to_owned(), title.to_owned());
    // One Codex does not list, as before anything was said in it, waits until it does.
    rename(&mut store, FIRST, "Release");
    assert!(to_tell(&store).is_empty());
    let listed = [thread(FIRST, 3), thread(SECOND, 9)];
    store.save_codex_threads(id, None, &listed).unwrap();
    rename(&mut store, SECOND, "Site");
    store
        .set_conversation_pinned(id, THIRD, true, Timestamp::UNIX_EPOCH)
        .unwrap();
    assert_eq!(
        to_tell(&store),
        [is(FIRST, "Release"), is(SECOND, "Site")],
        "none that is only pinned"
    );
    let told = |store: &mut Store, thread: &str, title: &str, name: &str| {
        store.codex_thread_titled(id, thread, title, name).unwrap();
    };
    told(&mut store, SECOND, "Site", "Site");
    assert_eq!(to_tell(&store), [is(FIRST, "Release")]);
    // It is called something else again before Codex answered.
    rename(&mut store, FIRST, "Version 2");
    told(&mut store, FIRST, "Release", "Release");
    assert_eq!(to_tell(&store), [is(FIRST, "Version 2")]);
    // Codex writes one another way, which is no reason to tell it again.
    rename(&mut store, SECOND, "The  site");
    told(&mut store, SECOND, "The  site", "The site");
    assert_eq!(to_tell(&store), [is(FIRST, "Version 2")]);
    // It renames none that is archived.
    let put_away = [archived(titled("Release"))];
    store.save_codex_threads(id, None, &put_away).unwrap();
    assert!(to_tell(&store).is_empty());
    let back = [titled("Release")];
    store.save_codex_threads(id, None, &back).unwrap();
    assert_eq!(to_tell(&store), [is(FIRST, "Version 2")]);
    let other = InstanceId::generate();
    assert!(store.codex_titles_to_tell(other).unwrap().is_empty());
}

#[test]
fn a_title_from_elsewhere_takes_the_place_of_one_that_codex_had() {
    let mut store = Store::open_in_memory().unwrap();
    let id = with_codex(&mut store);
    let save = |store: &mut Store, now: CodexThreadRecord| {
        store.save_codex_threads(id, None, &[now]).unwrap()
    };
    let rename = |store: &mut Store, title: &str| {
        store
            .set_conversation_title(id, FIRST, Some(title), Timestamp::UNIX_EPOCH)
            .unwrap();
    };
    save(&mut store, titled("In a terminal"));
    rename(&mut store, "Here");
    // What Codex was not told yet is newer than whatever it says.
    assert_eq!(save(&mut store, titled("In a terminal again")), Rows);
    assert_eq!(given(&store, id).as_deref(), Some("Here"));
    store
        .codex_thread_titled(id, FIRST, "Here", "Here")
        .unwrap();
    assert_eq!(save(&mut store, titled("Here")), Nothing);
    assert_eq!(given(&store, id).as_deref(), Some("Here"));

    assert_eq!(save(&mut store, titled("In a terminal")), Titles);
    assert_eq!(given(&store, id), None);
    assert!(store.codex_titles_to_tell(id).unwrap().is_empty());
    assert!(store.conversation_labels(id).unwrap().is_empty());
    // Its pin is no part of that, and one that is gone at once does not hide it.
    rename(&mut store, "In a terminal");
    store
        .set_conversation_pinned(id, FIRST, true, Timestamp::UNIX_EPOCH)
        .unwrap();
    let gone = [titled("In a terminal"), thread(SECOND, 9)];
    store.save_codex_threads(id, None, &gone).unwrap();
    assert_eq!(save(&mut store, titled("Elsewhere")), Titles);
    let labels = store.conversation_labels(id).unwrap();
    assert_eq!(labels.len(), 1);
    assert_eq!(labels[0].title, None);
    assert!(labels[0].pinned_at.is_some());
}

/// Codex makes a database that is gone anew from its records, which hold no names.
#[test]
fn a_name_that_codex_lost_stays_here() {
    let mut store = Store::open_in_memory().unwrap();
    let id = with_codex(&mut store);
    let in_a_terminal = CodexThreadRecord {
        title: Some("In a terminal".to_owned()),
        ..thread(SECOND, 9)
    };
    let named = [titled("Release"), in_a_terminal];
    store.save_codex_threads(id, None, &named).unwrap();
    store
        .set_conversation_title(id, FIRST, Some("Release"), Timestamp::UNIX_EPOCH)
        .unwrap();
    assert!(store.codex_titles_to_tell(id).unwrap().is_empty());

    let nameless = [thread(FIRST, 3), thread(SECOND, 9)];
    assert_eq!(store.save_codex_threads(id, None, &nameless).unwrap(), Rows);
    assert_eq!(given(&store, id).as_deref(), Some("Release"));
    let to_tell = store.codex_titles_to_tell(id).unwrap();
    assert_eq!(to_tell, [(FIRST.to_owned(), "Release".to_owned())]);
    let second = store.codex_thread(id, SECOND).unwrap().unwrap();
    assert_eq!(second.title.as_deref(), Some("In a terminal"));
    assert_eq!(
        store.save_codex_threads(id, None, &nameless).unwrap(),
        Nothing
    );
}

#[test]
fn one_to_delete_stays_marked_until_codex_lists_it_again() {
    let mut store = Store::open_in_memory().unwrap();
    let id = with_codex(&mut store);
    let listed = [thread(FIRST, 3), thread(SECOND, 9)];
    store.save_codex_threads(id, None, &listed).unwrap();
    assert!(store.want_codex_thread_deleted(id, FIRST).unwrap());
    assert!(!store.want_codex_thread_deleted(id, THIRD).unwrap());
    let is_archived = |store: &Store| {
        let threads = store.codex_threads(id).unwrap();
        let first = threads.into_iter().find(|thread| thread.thread == FIRST);
        first.unwrap().is_archived
    };
    assert!(is_archived(&store));
    // Codex says so as well, now and at every look, and it is spoken in no more.
    let put_away = [archived(thread(FIRST, 4)), thread(SECOND, 9)];
    for found in [&put_away, &put_away] {
        store.save_codex_threads(id, None, found).unwrap();
        assert_eq!(store.codex_threads_to_delete(id).unwrap(), [FIRST]);
    }
    // The person had Codex bring it back.
    store.save_codex_threads(id, None, &listed).unwrap();
    assert_eq!(
        store.codex_threads_to_delete(id).unwrap(),
        Vec::<String>::new()
    );
    store.save_codex_threads(id, None, &put_away).unwrap();
    assert!(is_archived(&store));
    assert_eq!(
        store.codex_threads_to_delete(id).unwrap(),
        Vec::<String>::new(),
        "one they put away themselves is theirs"
    );
    // They change their mind before Codex is asked for it.
    store.want_codex_thread_deleted(id, FIRST).unwrap();
    store.keep_codex_thread(id, FIRST).unwrap();
    assert_eq!(
        store.codex_threads_to_delete(id).unwrap(),
        Vec::<String>::new()
    );
    assert!(is_archived(&store), "Codex brings it back, not this");
}

#[test]
fn each_account_has_its_own_and_none_without_codex() {
    let mut store = Store::open_in_memory().unwrap();
    let id = with_codex(&mut store);
    let listed = [thread(FIRST, 3)];
    store.save_codex_threads(id, None, &listed).unwrap();
    let other = InstanceId::generate();
    assert_eq!(ids(&store, other), Vec::<String>::new());
    assert_eq!(
        store.save_codex_threads(other, None, &listed).unwrap(),
        Nothing,
        "nothing for an account that is gone"
    );
    store
        .set_has_codex(id, false, Timestamp::UNIX_EPOCH)
        .unwrap();
    assert_eq!(
        store.save_codex_threads(id, None, &listed).unwrap(),
        Nothing,
        "what was still on its way comes too late"
    );
    assert_eq!(ids(&store, id), Vec::<String>::new());
}
