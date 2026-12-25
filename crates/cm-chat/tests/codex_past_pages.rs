//! A Codex conversation's past read page by page, from the official server or from what was kept
//! of it: whatever the pages, they are the one history, without a gap and with nothing twice.

mod codex_official;

use cm_chat::codex::past::{Past, items};
use cm_chat_proto::limits::{MAX_PAGE_BYTES, encoded_len};
use cm_chat_proto::{ChatItem, ItemBody, ToolDetail, TurnEndReason};
use codex_official::reading::{ids, look, numbered, page, text};
use codex_official::turns::{
    FINDINGS, answered, compacted, conversation, heavy, id, open, output, review, said, turn,
    worked,
};
use codex_official::{Server, THREAD};
use pretty_assertions::assert_eq;
use proptest::prelude::*;
use serde_json::Value;

/// Everything before `place`, `limit` items at a time. `forgets`: each page by a reader that
/// knows of none before it, as after the daemon was restarted.
fn read_back(server: &mut Server, place: Option<&str>, limit: u32, forgets: bool) -> Vec<ChatItem> {
    let mut past = Past::new(THREAD);
    let mut place = place.map(str::to_owned);
    let mut read: Vec<ChatItem> = Vec::new();
    loop {
        if forgets {
            past = Past::new(THREAD);
        }
        let page = page(&mut past, server, place.as_deref(), Some(limit));
        let count = page.items.len();
        assert!(count <= limit as usize, "{count} of {limit}");
        assert_eq!(numbered(page.items.clone()), page.items);
        read.splice(0..0, page.items);
        let Some(earlier) = page.earlier else {
            return numbered(read);
        };
        assert_eq!(count, limit as usize, "a page that is not the last is full");
        assert!(is_cursor(&earlier), "{earlier:?}");
        place = Some(earlier);
    }
}

/// The whole history before turn number `turn`: none of it runs.
fn before_turn(server: &Server, turn: usize) -> Vec<ChatItem> {
    let newest = [worked(9999, 0)];
    let turns = [&server.turns[..turn], &newest].concat();
    let mut before = items(&turns);
    before.truncate(before.len() - items(&newest).len());
    before
}

/// Every place a page may end at, with how many items come before it.
fn places(server: &mut Server) -> Vec<(String, usize)> {
    let mut past = Past::new(THREAD);
    let mut before = items(&server.turns).len();
    let mut places = Vec::new();
    let mut place: Option<String> = None;
    loop {
        let page = page(&mut past, server, place.as_deref(), Some(1));
        before -= page.items.len();
        let Some(earlier) = page.earlier else {
            return places;
        };
        places.push((earlier.clone(), before));
        place = Some(earlier);
    }
}

/// What a cursor may be: with `hb.` before it, `chat.items` takes up to 1024 characters.
fn is_cursor(place: &str) -> bool {
    !place.is_empty() && place.len() < 1000 && !place.chars().any(char::is_control)
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 64, ..ProptestConfig::default() })]

    #[test]
    fn any_pages_are_the_one_history(
        kinds in prop::collection::vec(0_u8..12, 0..60),
        limit in 1_u32..60,
    ) {
        let mut server = Server::new(conversation(&kinds));
        let whole = items(&server.turns);
        prop_assert_eq!(read_back(&mut server, None, limit, false), whole);
    }

    #[test]
    fn a_reader_that_knows_nothing_goes_on_where_another_stopped(
        kinds in prop::collection::vec(0_u8..12, 0..40),
        limit in 7_u32..60,
    ) {
        let mut server = Server::new(conversation(&kinds));
        let whole = items(&server.turns);
        prop_assert_eq!(read_back(&mut server, None, limit, true), whole);
    }

    #[test]
    fn whoever_asks_gets_what_stands_before_their_place(
        kinds in prop::collection::vec(0_u8..12, 0..40),
        asked in prop::collection::vec((any::<prop::sample::Index>(), 1_u32..12), 1..12),
    ) {
        let mut server = Server::new(conversation(&kinds));
        let whole = items(&server.turns);
        let places = places(&mut server);
        let mut past = Past::new(THREAD);
        for (at, limit) in asked {
            let (place, before) = at.get(&places);
            let start = before.saturating_sub(limit as usize);
            let page = page(&mut past, &mut server, Some(place), Some(limit));
            prop_assert_eq!(page.items, numbered(whole[start..*before].to_vec()), "{}", place);
            prop_assert_eq!(page.earlier.is_some(), start > 0);
        }
    }

    #[test]
    fn goes_back_from_any_turn_that_was_only_heard(
        kinds in prop::collection::vec(0_u8..12, 0..40),
        from in any::<prop::sample::Index>(),
    ) {
        let mut server = Server::new(conversation(&kinds));
        let from = from.index(server.turns.len());
        // A place within a review is before all of it.
        let is_second = |at: &usize| {
            let kind = |at: usize| server.turns[at]["items"][0]["type"].as_str().expect("a type");
            let has_mark = |at: usize| kind(at) == "enteredReviewMode";
            let root = |at: usize| server.turns[at]["rootTurnId"].clone();
            *at > 0 && root(*at) == root(*at - 1) && (has_mark(*at) || has_mark(*at - 1))
        };
        let start = if is_second(&from) { from - 1 } else { from };
        let before = before_turn(&server, start);
        let place = format!("u-{}", id(from));
        prop_assert_eq!(read_back(&mut server, Some(&place), 50, false), before);
    }
}

#[test]
fn the_newest_page_of_a_long_conversation_takes_few_questions() {
    let mut server = Server::new((0..5000).map(|number| worked(number, 0)).collect());
    let page = page(&mut Past::new(THREAD), &mut server, None, Some(50));
    // Three rows a turn: the question, the answer and the end.
    assert_eq!(page.items.len(), 50);
    assert_eq!(
        page.items.last().expect("the end").id,
        format!("end-{}", id(4999))
    );
    assert!(server.asked.len() <= 3, "{:?}", server.asked);
}

#[test]
fn goes_on_from_a_turn_deep_in_a_long_conversation() {
    let mut server = Server::new((0..1000).map(|number| worked(number, 0)).collect());
    let place = format!("u-{}", id(120));
    let page = page(&mut Past::new(THREAD), &mut server, Some(&place), Some(6));
    let whole = items(&server.turns[..120]);
    assert_eq!(ids(&page.items), ids(&whole[whole.len() - 6..]));
    // A hundred turns at a time without their items, and once more to end right behind that one.
    assert_eq!(server.count("thread/turns/list"), 9 + 1 + 1);
}

#[test]
fn an_item_alone_is_a_place_too() {
    let mut server = Server::new(conversation(&[7, 1, 0, 9, 2, 5]));
    let whole = items(&server.turns);
    for (at, item) in whole.iter().enumerate() {
        let before = read_back(&mut server, Some(&item.id), 200, false);
        assert_eq!(ids(&before), ids(&whole[..at]), "before {}", item.id);
    }
}

#[test]
fn a_place_nobody_knows_is_none() {
    let mut server = Server::new(conversation(&[4, 5, 6]));
    let mut past = Past::new(THREAD);
    let gone = "01a00000-0000-7000-8000-000000000000";
    for place in [
        format!("u-{gone}"),
        format!("{gone} call_1@{gone}"),
        "msg-9".to_owned(),
    ] {
        assert_eq!(
            look(&mut past, &mut server, Some(&place), None),
            None,
            "{place}"
        );
    }
    // The reader is none the worse for it.
    let whole = items(&server.turns);
    assert_eq!(page(&mut past, &mut server, None, None).items, whole);
}

#[test]
fn all_there_is_comes_before_a_turn_the_server_lost() {
    let mut server = Server::new((0..230).map(|number| worked(number, 1)).collect());
    let newest = page(&mut Past::new(THREAD), &mut server, None, Some(30));
    let lost = id(230);
    server.asked.clear();
    for place in [format!("u-{lost}"), format!("{lost} call_1@{lost}")] {
        let before = page(&mut Past::new(THREAD), &mut server, Some(&place), Some(30));
        assert_eq!(before, newest, "{place}");
    }
    // It is not looked for among the older ones.
    let without_items = |params: &Value| params["itemsView"] == "notLoaded";
    let sought = server
        .asked
        .iter()
        .filter(|(_, params)| without_items(params));
    assert_eq!(sought.count(), 2);
}

#[test]
fn what_is_said_while_somebody_pages_back_moves_nothing() {
    let mut server = Server::new((0..40).map(|number| worked(number, 2)).collect());
    let mut past = Past::new(THREAD);
    let newest = page(&mut past, &mut server, None, Some(30));
    server.turns.push(worked(40, 3));
    let place = newest.earlier.as_deref();
    let older = page(&mut past, &mut server, place, Some(30));
    let again = page(&mut Past::new(THREAD), &mut server, place, Some(30));
    assert_eq!(older, again);
    let whole = items(&server.turns[..40]);
    let read: Vec<_> = older.items.into_iter().chain(newest.items).collect();
    assert_eq!(ids(&read), ids(&whole[whole.len() - 60..]));
}

#[test]
fn an_empty_conversation_has_an_empty_page() {
    let mut server = Server::new(Vec::new());
    let page = page(&mut Past::new(THREAD), &mut server, None, None);
    assert_eq!((page.items, page.earlier), (Vec::new(), None));
}

#[test]
fn turns_that_show_nothing_are_passed_over() {
    let mut turns = vec![worked(0, 0)];
    turns.extend((1..70).map(|number| turn(number, &[])));
    let mut server = Server::new(turns);
    let whole = items(&server.turns);
    let page = page(&mut Past::new(THREAD), &mut server, None, None);
    assert_eq!((page.items, page.earlier), (whole, None));
}

#[test]
fn compacting_shows_as_its_mark_and_no_end() {
    let mut server = Server::new(vec![worked(0, 0), compacted(1), worked(2, 0)]);
    let shown = page(&mut Past::new(THREAD), &mut server, None, None).items;
    let others = items(&[worked(0, 0), worked(2, 0)]);
    let of_it: Vec<_> = shown
        .iter()
        .filter(|item| !ids(&others).contains(&item.id.as_str()))
        .map(|item| match &item.body {
            ItemBody::Notice { code, .. } => (code.as_str(), item.fallback.is_some()),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(of_it, [("codex_compacted", true)]);
}

#[test]
fn a_conversation_the_server_was_never_shown_is_opened_once() {
    let mut server = Server::new(conversation(&[4, 5, 6]));
    server.is_unknown = true;
    let whole = items(&server.turns);
    let mut past = Past::new(THREAD);
    assert_eq!(page(&mut past, &mut server, None, None).items, whole);
    page(&mut past, &mut server, None, None);
    let opened = ["thread/resume", "thread/unsubscribe"].map(|method| server.count(method));
    assert_eq!(opened, [1, 1]);
}

#[test]
fn only_the_newest_turn_can_run() {
    let mut turns: Vec<_> = (0..9).map(|number| worked(number, 0)).collect();
    // The server says so of both while the conversation is at work.
    turns[3] = open(3, &[said(3, 0, "died")]);
    turns.push(open(9, &[said(9, 0, "runs")]));
    let mut server = Server::new(turns);
    let mut past = Past::new(THREAD);
    let page_of = |place: Option<String>, past: &mut Past, server: &mut Server| {
        page(past, server, place.as_deref(), None).items
    };
    let is_stopped = |item: &ChatItem| {
        let stopped = TurnEndReason::Stopped;
        matches!(&item.body, ItemBody::TurnEnd { reason, .. } if *reason == stopped)
    };
    let all = page_of(None, &mut past, &mut server);
    let stopped: Vec<_> = all.iter().filter(|item| is_stopped(item)).collect();
    assert_eq!(stopped.len(), 1);
    assert_eq!(stopped[0].id, format!("end-{}", id(3)));
    assert!(matches!(
        all.last().expect("one").body,
        ItemBody::User { .. }
    ));
    // A page whose newest turn is the one it died on says the same.
    let older = page_of(
        Some(format!("u-{}", id(4))),
        &mut Past::new(THREAD),
        &mut server,
    );
    assert!(is_stopped(older.last().expect("one")));
}

#[test]
fn no_page_cuts_a_review_in_two() {
    for is_turned in [false, true] {
        // The pages are read five turns at a time at first: the review lies across their border.
        for behind in 3..7 {
            let mut turns = vec![worked(0, 0), worked(1, 0)];
            turns.extend(review(2, is_turned));
            turns.extend((4..4 + behind).map(|number| worked(number, 0)));
            let mut server = Server::new(turns);
            let whole = items(&server.turns);
            let read = read_back(&mut server, None, 4, false);
            assert_eq!(read, whole, "{behind} behind it, turned: {is_turned}");
            let is_found = |item: &&ChatItem| matches!(&item.body, ItemBody::Assistant { text, .. } if text == FINDINGS);
            assert_eq!(read.iter().filter(is_found).count(), 1);
        }
    }
}

#[test]
fn a_review_is_whole_for_a_reader_that_begins_within_it() {
    for is_turned in [false, true] {
        // The server lists a hundred turns at a time: the review lies across the border of two.
        for behind in 97..102 {
            let mut turns = vec![worked(0, 0)];
            turns.extend(review(1, is_turned));
            turns.extend((3..3 + behind).map(|number| worked(number, 0)));
            let mut server = Server::new(turns);
            let whole = items(&server.turns);
            let end = whole
                .iter()
                .position(|item| item.id.ends_with(&id(3)))
                .expect("the next");
            for (place, before) in places(&mut server) {
                if before > end {
                    continue;
                }
                let read = read_back(&mut server, Some(&place), 200, false);
                let named = format!("{behind} behind it, turned: {is_turned}, before {place}");
                assert_eq!(ids(&read), ids(&whole[..before]), "{named}");
            }
        }
    }
}

fn is_call(item: &ChatItem) -> bool {
    matches!(item.body, ItemBody::Tool(_))
}

#[test]
fn what_the_relay_cuts_from_a_page_is_read_again_piece_by_piece() {
    let mut server = Server::new(vec![heavy(0, 2), heavy(1, 40)]);
    let mut past = Past::new(THREAD);
    let page = page(&mut past, &mut server, None, None);
    let whole = items(&server.turns);
    assert_eq!(ids(&page.items), ids(&whole));
    let calls: Vec<_> = page.items.iter().filter(|item| is_call(item)).collect();
    assert_eq!(calls.len(), 42);
    for call in [calls[0], calls[2], calls[41]] {
        let text = text(&mut past, &mut server, &call.id, None);
        assert_eq!(text, Some(output()), "{}", call.id);
    }
    // Nothing was missing: only the page itself had to be read again.
    assert_eq!(server.count("thread/turns/list"), 1);
}

#[test]
fn an_older_server_gives_what_the_relay_leaves_of_a_page() {
    let mut server = Server::new(vec![heavy(0, 20), heavy(1, 20)]);
    server.is_old = true;
    let page = page(&mut Past::new(THREAD), &mut server, None, None);
    assert_eq!(ids(&page.items), ids(&items(&server.turns)));
    assert_eq!(server.count("thread/items/list"), 1);
}

#[test]
fn a_page_holds_as_much_as_one_answer_may() {
    let mut server = Server::new((0..3).map(|number| heavy(number, 35)).collect());
    let whole = items(&server.turns);
    let mut past = Past::new(THREAD);
    let mut place = None;
    let mut read = Vec::new();
    loop {
        let page = page(&mut past, &mut server, place.as_deref(), None);
        assert!(encoded_len(&page.items).expect("JSON") <= MAX_PAGE_BYTES);
        read.splice(0..0, page.items);
        place = page.earlier;
        if place.is_none() {
            break;
        }
    }
    assert_eq!(ids(&read), ids(&whole));
}

#[test]
fn the_newest_calls_of_a_page_have_all_their_output_at_hand() {
    let has_all = |item: &ChatItem| match &item.body {
        ItemBody::Tool(call) => matches!(call.detail, Some(ToolDetail::Bash { .. })),
        _ => true,
    };
    for (calls, is_whole) in [(8, true), (40, false)] {
        let mut server = Server::new(vec![heavy(0, calls)]);
        let page = page(&mut Past::new(THREAD), &mut server, None, None);
        let short = page.items.iter().rposition(|item| !has_all(item));
        assert_eq!(short.is_none(), is_whole, "{calls}");
        assert!(
            page.items
                .iter()
                .rfind(|item| is_call(item))
                .is_some_and(has_all)
        );
        // The others have the start and the end of it.
        let is_told = |item: &ChatItem| match &item.body {
            ItemBody::Tool(call) => call
                .output
                .as_ref()
                .is_some_and(|output| !output.is_empty()),
            _ => true,
        };
        assert!(page.items.iter().all(is_told));
    }
}

#[test]
fn a_long_text_comes_whole_in_its_pages() {
    let long = "长长的一句话。".repeat(20_000);
    let mut turns: Vec<_> = (0..60).map(|number| worked(number, 0)).collect();
    turns[7] = turn(7, &[said(7, 0, "tell me"), answered(7, 1, &long)]);
    let mut server = Server::new(turns);
    let whole = items(&server.turns);
    let of_seven = |item: &&ChatItem| item.id.starts_with("agentMessage-000007");
    let item = whole.iter().find(of_seven).expect("the answer");
    let ItemBody::Assistant { text: shown, .. } = &item.body else {
        panic!("{item:?}");
    };
    assert!(shown.len() < long.len());
    // Whoever knows its turn is asked no more than that turn, and nobody asks again for the rest.
    let mut past = Past::new(THREAD);
    let near = id(7);
    let found = text(&mut past, &mut server, &item.id, Some(&near));
    assert_eq!(found.as_deref(), Some(long.as_str()));
    assert_eq!(server.count("thread/turns/list"), 0);
    let asked = server.asked.len();
    // Without any of that it is looked for from the newest back.
    let found = text(&mut Past::new(THREAD), &mut server, &item.id, None);
    assert_eq!(found.as_deref(), Some(long.as_str()));
    assert!(server.asked.len() > asked);
}

#[test]
fn a_call_is_found_by_the_turn_its_id_names() {
    let mut server = Server::new((0..300).map(|number| worked(number, 2)).collect());
    let mut past = Past::new(THREAD);
    let item = format!("call_2@{}", id(5));
    assert_eq!(
        text(&mut past, &mut server, &item, None).as_deref(),
        Some("line 2\n")
    );
    assert_eq!(server.count("thread/turns/list"), 0);
    let ask = &mut |method: &str, params| server.answer(method, params);
    let found = past.item(&item, None, ask).expect("an answer");
    assert_eq!(found.expect("the call").id, item);
}

#[test]
fn an_item_there_is_not_has_no_text() {
    let mut server = Server::new(conversation(&[4, 5, 6]));
    let mut past = Past::new(THREAD);
    let end = format!("end-{}", id(0));
    for item in ["msg-nobody-has-seen", end.as_str()] {
        assert_eq!(text(&mut past, &mut server, item, None), None, "{item}");
    }
}

#[test]
fn what_the_server_refuses_is_told_as_it_said_it() {
    let refused = "thread not loaded: x";
    let mut ask = |_: &str, _: Value| Err::<Value, _>(refused);
    let mut past = Past::new(THREAD);
    assert_eq!(past.page(None, None, &mut ask), Err(refused));
    assert_eq!(past.item("a", None, &mut ask), Err(refused));
}
