use std::sync::{Arc, Mutex};

use pretty_assertions::assert_eq;

use super::super::link::testing::{Asked, scripted};
use super::*;

const FIRST: &str = "01a2a58a-c40a-77e1-b2ea-916fb4e8b7a8";
const SECOND: &str = "01a2a27a-e2d7-7c91-8af3-68f05c719ae6";

/// A row as the official program 0.180.0 gives it, but for the fields nothing here reads.
fn row(id: &str, changes: Value) -> Value {
    let mut row = json!({
        "id": id,
        "sessionId": id,
        "forkedFromId": null,
        "attachedToThreadId": null,
        "parentThreadId": null,
        "preview": "The first line\nand the second   line of it",
        "ephemeral": false,
        "createdAt": 1_798_073_664,
        "updatedAt": 1_798_073_670,
        "recencyAt": 1_798_073_668,
        "status": { "type": "idle" },
        "cwd": "/Users/me/app",
        "source": "vscode",
        "name": null,
        "turns": [],
    });
    row.as_object_mut()
        .unwrap()
        .extend(changes.as_object().unwrap().clone());
    row
}

fn page(rows: Vec<Value>, next: Option<&str>) -> (&'static str, Result<Value, Value>) {
    let page = json!({ "data": rows, "readStates": {}, "nextCursor": next });
    ("thread/list", Ok(page))
}

/// What a reading of `which` finds where Codex answers so in turn, and what it was asked.
async fn read_with(
    which: &Which,
    answers: Vec<(&'static str, Result<Value, Value>)>,
) -> (Option<Found>, Arc<Mutex<Vec<Asked>>>) {
    let (link, asked) = scripted(answers).await;
    (read(&link, which).await, asked)
}

fn at(seconds: i64) -> Timestamp {
    Timestamp::from_second(seconds).unwrap()
}

#[test]
fn a_row_is_named_and_dated_as_the_list_shows_it() {
    let read = |changes| thread(&row(FIRST, changes), false);
    let plain = CodexThreadRecord {
        thread: FIRST.to_owned(),
        cwd: "/Users/me/app".to_owned(),
        title: None,
        preview: Some("The first line".to_owned()),
        is_headless: false,
        is_archived: false,
        created_at: at(1_798_073_664),
        updated_at: at(1_798_073_668),
    };
    assert_eq!(read(json!({})), Some(plain.clone()));
    let with = |change: fn(&mut CodexThreadRecord)| {
        let mut thread = plain.clone();
        change(&mut thread);
        Some(thread)
    };
    let named = read(json!({ "name": " Login\npage\u{7} " }));
    assert_eq!(named, with(|it| it.title = Some("Login page".into())));
    assert_eq!(read(json!({ "name": " " })), Some(plain.clone()));
    let long = read(json!({ "name": "x".repeat(5000) })).unwrap();
    assert_eq!(long.title.unwrap().len(), MAX_TITLE);
    let headless = read(json!({ "source": "exec" }));
    assert_eq!(headless, with(|it| it.is_headless = true));
    let pasted = read(json!({ "preview": "<pasted_content>\n---\n</pasted_content>" }));
    assert_eq!(pasted, with(|it| it.preview = Some(String::new())));
    // The latter is how it writes a message of pictures alone.
    for preview in ["", "[Image]"] {
        let wordless = read(json!({ "preview": preview }));
        assert_eq!(wordless, with(|it| it.preview = None), "{preview}");
    }
    let of_a_picture = read(json!({ "preview": "[Image] is not shown" })).unwrap();
    assert_eq!(of_a_picture.preview.unwrap(), "[Image] is not shown");
    let undated = read(json!({ "recencyAt": null }));
    assert_eq!(undated, with(|it| it.updated_at = at(1_798_073_670)));
    let archived = thread(&row(&FIRST.to_uppercase(), json!({})), true);
    assert_eq!(archived, with(|it| it.is_archived = true));
}

#[test]
fn what_is_no_conversation_of_the_persons_is_passed_over() {
    for changes in [
        json!({ "parentThreadId": SECOND, "source": { "subAgent": "review" } }),
        json!({ "attachedToThreadId": SECOND }),
        json!({ "ephemeral": true }),
        json!({ "id": "../../etc" }),
        json!({ "id": null }),
        json!({ "cwd": "" }),
        json!({ "cwd": "x".repeat(MAX_CWD + 1) }),
        json!({ "createdAt": null }),
        json!({ "createdAt": i64::MAX }),
    ] {
        assert_eq!(
            thread(&row(FIRST, changes.clone()), false),
            None,
            "{changes}"
        );
    }
}

#[tokio::test]
async fn all_of_them_are_read_page_by_page_archived_ones_too() {
    let later = json!({ "updatedAt": 1_798_073_700 });
    let answers = vec![
        page(vec![row(FIRST, json!({}))], Some("1798073664|a")),
        page(vec![row(SECOND, json!({}))], None),
        page(vec![row(SECOND, later)], None),
    ];
    let (found, asked) = read_with(&Which::All, answers).await;
    let found = found.unwrap();
    let is_archived = |thread: &str| found.threads[thread].is_archived;
    assert_eq!(found.threads.len(), 2);
    // The second was archived between the pages.
    assert_eq!((is_archived(FIRST), is_archived(SECOND)), (false, true));
    // Which is no time that it was spoken in.
    assert_eq!(found.threads[SECOND].updated_at, at(1_798_073_668));
    let changed = [(FIRST, 1_798_073_670), (SECOND, 1_798_073_700)];
    let changed = changed.map(|(thread, seconds)| (thread.to_owned(), at(seconds)));
    assert_eq!(found.changed, HashMap::from(changed));
    let asked = asked.lock().unwrap();
    let first = json!({
        "archived": false,
        "limit": 100,
        "sortKey": "created_at",
        "modelProviders": [],
        "sourceKinds": ["cli", "vscode", "exec", "appServer", "unknown"],
        "useStateDbOnly": true,
    });
    assert_eq!(asked[0].1, first);
    assert_eq!(asked[1].1["cursor"], "1798073664|a");
    assert_eq!(asked[2].1["archived"], true);
    assert_eq!(asked[2].1["cursor"], Value::Null);
}

#[tokio::test]
async fn some_are_asked_for_by_their_ids() {
    let which = Which::one(SECOND).and(Which::one(FIRST));
    let answers = vec![page(vec![row(FIRST, json!({}))], None), page(vec![], None)];
    let (found, asked) = read_with(&which, answers).await;
    assert_eq!(found.unwrap().threads.len(), 1);
    for asked in asked.lock().unwrap().iter() {
        assert_eq!(asked.1["includedThreadIds"], json!([SECOND, FIRST]));
    }
}

#[tokio::test]
async fn a_part_of_them_is_none() {
    let refused = || {
        (
            "thread/list",
            Err(json!({ "code": -32600, "message": "no" })),
        )
    };
    for answers in [
        vec![page(vec![row(FIRST, json!({}))], None), refused()],
        vec![page(vec![], Some("more")), refused()],
        vec![("thread/list", Ok(json!({ "data": null })))],
    ] {
        assert!(read_with(&Which::All, answers).await.0.is_none());
    }
}

#[test]
fn many_at_once_are_all() {
    let many = |from: usize, to: usize| {
        let ids = (from..to).map(|number| format!("{number:08x}-e2d7-7c91-8af3-68f05c719ae6"));
        Which::These(ids.collect())
    };
    assert_eq!(many(0, 60).and(many(40, 100)), many(0, 100));
    assert_eq!(many(0, 60).and(many(60, 101)), Which::All);
    assert_eq!(many(0, 1).and(Which::All), Which::All);
    assert_eq!(Which::All.and(many(0, 1)), Which::All);
    assert_eq!(Which::All.ids(), None);
}

#[test]
fn news_name_the_conversation_they_are_of() {
    let of = |method: &str, params: Value| {
        let news = json!({ "method": method, "params": params });
        told_of(&news).map(str::to_owned)
    };
    let known = Some(FIRST.to_owned());
    assert_eq!(
        of("thread/started", json!({ "thread": row(FIRST, json!({})) })),
        known
    );
    for method in [
        "thread/status/changed",
        "thread/name/updated",
        "thread/archived",
        "thread/unarchived",
        "thread/deleted",
    ] {
        assert_eq!(of(method, json!({ "threadId": FIRST })), known, "{method}");
        assert_eq!(of(method, json!({ "threadId": "x" })), None, "{method}");
        assert_eq!(of(method, Value::Null), None, "{method}");
    }
    assert_eq!(of("account/updated", json!({ "threadId": FIRST })), None);
}

#[test]
fn whoever_looks_has_old_ones_read_again() {
    let now = Instant::now();
    let after = |seconds| now + Duration::from_secs(seconds);
    for (is_open, seconds, expected) in [
        (true, 59, false),
        (true, 60, true),
        (false, 60, false),
        (false, 600, true),
    ] {
        let is_old = is_old(Some(now), after(seconds), is_open);
        assert_eq!(is_old, expected, "{is_open}, {seconds}");
    }
    assert!(is_old(None, now, false));
}
