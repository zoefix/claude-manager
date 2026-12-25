//! What is kept of a Codex conversation for when there is no server to ask: only what came of it
//! since is read again, and what was kept reads as the server's own pages do.

mod codex_official;

use cm_chat::codex::past::{Past, ShownTurn, Since, items};
use cm_chat_proto::{ChatItem, ItemBody, Timestamp, ToolDetail};
use codex_official::reading::{look, numbered, page, text};
use codex_official::turns::{
    answered, conversation, heavy, id, looked, open, output, ran, review, said, turn, worked,
};
use codex_official::{Server, THREAD};
use pretty_assertions::assert_eq;
use proptest::prelude::*;
use serde_json::{Value, json};

/// Enough for any conversation here.
const ROOM: usize = 64 * 1024 * 1024;

/// What came since `kept`.
fn since(server: &mut Server, kept: &[ShownTurn], room: usize) -> Since {
    let is_known = |turn: &str| kept.iter().any(|one| one.ids.iter().any(|id| id == turn));
    let ask = &mut |method: &str, params| server.answer(method, params);
    let since = Past::new(THREAD).since(&is_known, room, ask);
    since.expect("an answer")
}

fn items_of(turns: &[ShownTurn]) -> Vec<ChatItem> {
    let items = turns.iter().flat_map(|turn| turn.items.clone());
    numbered(items.collect())
}

/// A turn that is over, as it stood before.
fn open_again(turn: &Value) -> Value {
    let mut turn = turn.clone();
    turn["status"] = json!("inProgress");
    turn["completedAt"] = Value::Null;
    turn["durationMs"] = Value::Null;
    turn
}

/// As it comes back from a file.
fn read_again(turn: &ShownTurn) -> (String, ShownTurn) {
    let mut packed = turn.clone();
    packed.pack();
    let line = serde_json::to_string(&packed).expect("JSON");
    let mut read: ShownTurn = serde_json::from_str(&line).expect("a turn");
    read.unpack();
    (line, read)
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 64, ..ProptestConfig::default() })]

    #[test]
    fn the_pages_of_what_was_kept_are_the_servers(
        kinds in prop::collection::vec(0_u8..12, 0..60),
        limit in 1_u32..60,
    ) {
        let mut server = Server::new(conversation(&kinds));
        let kept = since(&mut server, &[], ROOM).turns;
        let kept: Vec<_> = kept.iter().map(|turn| read_again(turn).1).collect();
        let mut official = Past::new(THREAD);
        let mut copy = Past::kept(THREAD, kept, false);
        let mut place: Option<String> = None;
        loop {
            // Whoever began with the one goes on with the other.
            let shown = page(&mut official, &mut server, place.as_deref(), Some(limit));
            let asked = server.asked.len();
            let same = page(&mut copy, &mut server, place.as_deref(), Some(limit));
            prop_assert_eq!(server.asked.len(), asked, "a copy asks nobody");
            prop_assert_eq!(&same, &shown);
            place = shown.earlier;
            if place.is_none() {
                break;
            }
        }
    }

    #[test]
    fn what_came_since_goes_on_where_what_was_kept_ends(
        kinds in prop::collection::vec(0_u8..12, 1..50),
        at in any::<prop::sample::Index>(),
    ) {
        let whole = conversation(&kinds);
        // Both turns of a review begin and end together.
        let root = |at: usize| whole[at]["rootTurnId"].as_str();
        let first = at.index(whole.len());
        let first = if first > 0 && root(first) == root(first - 1) { first + 1 } else { first };
        let mut server = Server::new(Vec::new());
        let mut kept: Vec<ShownTurn> = Vec::new();
        for end in [first, whole.len()] {
            server.turns = whole[..end].to_vec();
            let since = since(&mut server, &kept, ROOM);
            let is_it = |turn: &ShownTurn| turn.ids.iter().any(|id| Some(id) == since.after.as_ref());
            kept.truncate(kept.iter().position(is_it).map_or(0, |after| after + 1));
            kept.extend(since.turns);
        }
        let all: Vec<_> = kept.iter().flat_map(|turn| turn.items.clone()).collect();
        let shown = items(&whole);
        prop_assert_eq!(all.len(), shown.len());
        prop_assert_eq!(numbered(all), shown);
    }
}

#[test]
fn everything_comes_first_and_then_what_is_new() {
    let mut server = Server::new(conversation(&[4, 1, 0, 3, 9, 2]));
    let first = since(&mut server, &[], ROOM);
    assert_eq!(items_of(&first.turns), items(&server.turns));
    assert_eq!(
        (&first.after, first.is_cut, first.is_running),
        (&None, false, false)
    );

    let known = server.turns.len();
    let last = Some(id(known - 1));
    let nothing = Since {
        after: last.clone(),
        ..Since::default()
    };
    assert_eq!(since(&mut server, &first.turns, ROOM), nothing);

    server
        .turns
        .extend([worked(known, 2), worked(known + 1, 0)]);
    let next = since(&mut server, &first.turns, ROOM);
    assert_eq!((&next.after, next.is_cut), (&last, false));
    assert_eq!(items_of(&next.turns), items(&server.turns[known..]));
}

#[test]
fn a_turn_is_kept_once_it_is_over() {
    let mut server = Server::new(vec![worked(0, 1), open(1, &[said(1, 0, "go")])]);
    let first = since(&mut server, &[], ROOM);
    assert!(first.is_running);
    assert_eq!(items_of(&first.turns), items(&server.turns[..1]));
    server.turns[1] = worked(1, 3);
    let next = since(&mut server, &first.turns, ROOM);
    assert_eq!((next.is_running, next.after), (false, Some(id(0))));
    assert_eq!(items_of(&next.turns), items(&server.turns[1..]));
}

#[test]
fn a_turn_that_goes_on_is_asked_about_without_what_is_in_it() {
    let mut server = Server::new(vec![worked(0, 1)]);
    let kept = since(&mut server, &[], ROOM).turns;
    let so_far = [said(1, 0, "go"), ran(1, 1, &output())];
    let review = review(1, false).map(|half| open_again(&half));
    for running in [vec![open(1, &so_far)], review.to_vec()] {
        let began = running[0]["startedAt"].as_i64().expect("seconds");
        server.turns.truncate(1);
        server.turns.extend(running);
        server.asked.clear();
        let goes_on = Since {
            after: Some(id(0)),
            is_running: true,
            running_since: Timestamp::from_second(began).ok(),
            ..Since::default()
        };
        assert_eq!(since(&mut server, &kept, ROOM), goes_on);
        let asked: Vec<_> = server
            .asked
            .iter()
            .map(|(_, asked)| &asked["itemsView"])
            .collect();
        assert_eq!(asked, ["notLoaded"]);
    }
}

#[test]
fn one_that_the_server_died_on_is_over_once_another_runs() {
    // It says of both that they go on while the conversation is at work.
    let turns = [
        worked(0, 1),
        open(1, &[said(1, 0, "go")]),
        open(2, &[said(2, 0, "on")]),
    ];
    let mut server = Server::new(turns.to_vec());
    let first = since(&mut server, &[], ROOM);
    let broken_off: Vec<bool> = first.turns.iter().map(|turn| turn.is_broken_off).collect();
    assert_eq!((broken_off, first.is_running), (vec![false, true], true));
    let next = since(&mut server, &first.turns, ROOM);
    assert_eq!((next.after, next.turns.len()), (Some(id(1)), 0));
}

#[test]
fn a_turn_that_begins_meanwhile_hides_none() {
    let mut server = Server::new((0..3).map(|number| worked(number, 0)).collect());
    let ask = &mut |method: &str, params| {
        let answer = server.answer(method, params);
        if server.asked.len() == 1 {
            server.turns.push(open(3, &[said(3, 0, "go")]));
        }
        answer
    };
    let since = Past::new(THREAD).since(&|turn| turn == id(0), ROOM, ask);
    let since = since.expect("an answer");
    assert_eq!((since.after, since.is_running), (Some(id(0)), true));
    assert_eq!(items_of(&since.turns), items(&server.turns[1..3]));
}

#[test]
fn a_turn_without_an_end_of_its_own_says_so() {
    // As one reads that runs in a program the server does not know of.
    let mut stopped = worked(1, 1);
    stopped["status"] = json!("interrupted");
    let mut elsewhere = open(2, &[said(2, 0, "go")]);
    elsewhere["status"] = json!("interrupted");
    let mut server = Server::new(vec![worked(0, 1), stopped, elsewhere]);
    let kept = since(&mut server, &[], ROOM).turns;
    let broken_off: Vec<bool> = kept.iter().map(|turn| turn.is_broken_off).collect();
    assert_eq!(broken_off, [false, false, true]);
    assert_eq!(read_again(&kept[2]).1, kept[2]);
}

#[test]
fn turns_that_are_no_more_are_told_by_the_last_that_is() {
    let mut server = Server::new((0..9).map(|number| worked(number, 0)).collect());
    let kept = since(&mut server, &[], ROOM).turns;
    server.turns.truncate(4);
    server.turns.push(worked(20, 1));
    let next = since(&mut server, &kept, ROOM);
    assert_eq!(next.after, Some(id(3)));
    assert_eq!(items_of(&next.turns), items(&server.turns[4..]));
    server.turns = vec![worked(30, 0)];
    let next = since(&mut server, &kept, ROOM);
    assert_eq!((next.after, next.turns.len()), (None, 1));
}

#[test]
fn what_there_is_no_room_for_is_the_oldest() {
    let mut server = Server::new((0..30).map(|number| heavy(number, 2)).collect());
    let some = since(&mut server, &[], 1024 * 1024);
    let count = some.turns.len();
    assert!(some.is_cut && (2..30).contains(&count), "{count}");
    assert_eq!(items_of(&some.turns), items(&server.turns[30 - count..]));
    // The newest is there however long it is.
    let one = since(&mut server, &[], 1);
    assert_eq!((one.turns.len(), one.is_cut), (1, true));
}

#[test]
fn nobody_opens_a_conversation_to_keep_it() {
    let mut server = Server::new(conversation(&[4, 5]));
    server.is_unknown = true;
    assert_eq!(since(&mut server, &[], ROOM), Since::default());
    assert_eq!(server.count("thread/resume"), 0);
}

#[test]
fn a_long_conversation_is_kept_in_few_questions() {
    let mut server = Server::new((0..2000).map(|number| worked(number, 0)).collect());
    let kept = since(&mut server, &[], ROOM).turns;
    assert_eq!(kept.len(), 2000);
    assert!(server.asked.len() <= 25, "{}", server.asked.len());
    server.asked.clear();
    server.turns.push(worked(2000, 0));
    assert_eq!(since(&mut server, &kept, ROOM).turns.len(), 1);
    // It looks how many are new, and reads those alone.
    let read = |(_, asked): &(String, Value)| {
        let view = asked["itemsView"].as_str().map(str::to_owned);
        (view, asked["limit"].as_u64())
    };
    let read: Vec<_> = server.asked.iter().map(read).collect();
    let expected = [("notLoaded", 20), ("full", 1)];
    assert_eq!(
        read,
        expected.map(|(view, limit)| (Some(view.to_owned()), Some(limit)))
    );
}

#[test]
fn a_long_text_is_whole_in_what_was_kept() {
    let mut server = Server::new(vec![heavy(0, 3), worked(1, 1)]);
    let kept = since(&mut server, &[], ROOM).turns;
    let kept = kept.iter().map(|turn| read_again(turn).1).collect();
    server.asked.clear();
    let mut copy = Past::kept(THREAD, kept, false);
    let call = format!("call_2@{}", id(0));
    assert_eq!(text(&mut copy, &mut server, &call, None), Some(output()));
    assert_eq!(text(&mut copy, &mut server, "nobody-has-it", None), None);
    let gone = "u-01a00000-0000-7000-8000-000000000000";
    let ask = &mut |method: &str, params| server.answer(method, params);
    assert_eq!(copy.page(Some(gone), None, ask), Ok(None));
    assert_eq!(server.asked.len(), 0, "a copy asks nobody");
}

#[test]
fn all_that_was_kept_comes_before_the_turn_that_ran_then() {
    let mut server = Server::new(conversation(&[4, 1, 2, 5]));
    let kept = since(&mut server, &[], ROOM).turns;
    let running = server.turns.len();
    let mut copy = Past::kept(THREAD, kept, false);
    let newest = page(&mut copy, &mut server, None, Some(5));
    let turn = id(running);
    for place in [format!("u-{turn}"), format!("{turn} call_1@{turn}")] {
        let before = page(&mut copy, &mut server, Some(&place), Some(5));
        assert_eq!(before, newest, "{place}");
    }
}

#[test]
fn what_was_not_kept_is_for_the_server_to_tell() {
    let mut server = Server::new((0..9).map(|number| worked(number, 1)).collect());
    let mut kept = since(&mut server, &[], ROOM).turns;
    kept.drain(..4);
    let mut copy = Past::kept(THREAD, kept, true);
    let first = page(&mut copy, &mut server, None, None);
    let oldest = format!("u-{}", id(4));
    assert_eq!(first.earlier.as_ref(), Some(&oldest));
    assert_eq!(look(&mut copy, &mut server, Some(&oldest), None), None);
    let official = page(&mut Past::new(THREAD), &mut server, Some(&oldest), None);
    assert_eq!(official.items, items(&server.turns[..4]));
}

#[test]
fn what_a_command_printed_is_kept_once() {
    let mut server = Server::new(vec![heavy(0, 8), worked(1, 2)]);
    let turns = since(&mut server, &[], ROOM).turns;
    let shares: Vec<_> = turns
        .iter()
        .map(|turn| {
            let (line, read) = read_again(turn);
            assert_eq!(&read, turn);
            let whole = serde_json::to_string(turn).expect("JSON");
            line.len() * 100 / whole.len()
        })
        .collect();
    // It would be there three times: whole, in the detail, and its start and end in the item.
    assert!(shares[0] < 70, "{shares:?}");
    assert_eq!(shares[1], 100, "what is short stays as it is");
}

#[test]
fn a_picture_a_tool_gave_back_is_not_kept() {
    let mut server = Server::new(vec![looked(0)]);
    let kept = since(&mut server, &[], ROOM).turns;
    let picture = |turn: &ShownTurn| {
        turn.items.iter().find_map(|item| {
            if let ItemBody::Tool(call) = &item.body
                && let Some(ToolDetail::Image { data, bytes, .. }) = &call.detail
            {
                return Some((data.clone(), *bytes));
            }
            None
        })
    };
    let (data, bytes) = picture(&kept[0]).expect("a picture");
    assert!(data.is_some());
    let (_, read) = read_again(&kept[0]);
    assert_eq!(picture(&read), Some((None, bytes)));
}

/// The server lists what ended first, which is a plan before the rest of its message.
#[test]
fn a_plan_is_kept_where_it_was_seen() {
    let planned = |number: usize, words: Option<usize>| {
        let mut plan = answered(number, 1, "# Do it");
        plan["type"] = json!("plan");
        plan["id"] = json!(format!("plan-{number:016}"));
        let mut items = vec![said(number, 0, "plan it"), plan];
        items.extend(words.map(|place| answered(number, place, "Here it is.")));
        turn(number, &items)
    };
    // The words led to it, only followed it, or there were none.
    let turns = vec![planned(0, Some(1)), planned(1, Some(2)), planned(2, None)];
    let mut server = Server::new(turns);
    let kept = since(&mut server, &[], ROOM).turns;
    let kept: Vec<_> = kept.iter().map(|turn| read_again(turn).1).collect();
    let copy = page(
        &mut Past::kept(THREAD, kept, false),
        &mut server,
        None,
        None,
    );
    let official = page(&mut Past::new(THREAD), &mut server, None, None);
    assert_eq!(copy, official);
    let said = official.items.iter().filter_map(|item| match &item.body {
        ItemBody::Assistant { text, .. } => Some(text.as_str()),
        _ => None,
    });
    let said: Vec<&str> = said.collect();
    let seen = [
        "Here it is.",
        "# Do it",
        "# Do it",
        "Here it is.",
        "# Do it",
    ];
    assert_eq!(said, seen);
}
