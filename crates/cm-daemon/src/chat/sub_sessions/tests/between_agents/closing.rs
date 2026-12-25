//! One of the two comes up, is stopped, closes or is deleted while the other counts on it: nobody
//! is asked twice, nobody waits for what will not come, and nothing is kept of what is gone.

use cm_chat::translate::is_starting;
use cm_chat_proto::Card;
use pretty_assertions::assert_eq;

use super::*;

/// The start card of `side` that request `7` put up.
async fn start_card(side: &Side) -> Card {
    let item = side.live.runner.item("request-7".to_owned()).await;
    match item.expect("it runs").expect("a card").body {
        ItemBody::Card(card) => *card,
        other => panic!("no card: {other:?}"),
    }
}

/// While the other one comes up its card asks nobody: a late Skip changes nothing. With the same
/// agent the card says nothing of its own until the plugin does, as it always did.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_on_its_way_can_no_longer_be_skipped() {
    for (agent, is_told) in [(Some(Codex), true), (None, false)] {
        let world = World::with(&[Claude, Codex]);
        let parent = world.open(Claude, PARENT, None).await;
        let ask = "Hand the login page to another one";
        parent.is_told_by_the_person(world.rules(), ask).await;
        let mut input = json!({"title": "Login", "prompt": "Fix the login page", "isAsked": true});
        if let Some(agent) = agent {
            input["agent"] = json!(agent.as_str());
        }
        parent.script.line(json!({
            "type": "permission", "id": "7", "kind": "session", "tool": "mcp__cm__start_session",
            "input": input,
        }));
        let request = ChatAppRequest {
            id: "7".to_owned(),
            kind: AppRequestKind::StartSession,
            input: Some(input),
            is_withdrawn: false,
        };
        assert!(world.rules().request(&parent.live, request));
        let of_parent =
            |live: &Arc<Live>| live.runner.status().borrow().parent.as_deref() == Some(PARENT);
        let found = || world.service.lives().into_iter().find(of_parent);
        let child = until("a sub-session", found).await;

        assert_eq!(is_starting(&start_card(&parent).await), is_told);
        if is_told {
            let skip = CardAnswer::SubSession { is_started: false };
            let late = world.answers(&parent, "request-7", skip).await;
            assert!(
                matches!(late, Ok(ChatCommandResult::AlreadyAnswered { .. })),
                "{late:?}"
            );
            assert!(parent.script.sent("answer").is_empty(), "not up yet");
        }
        let session = child.chat().session;
        let _child = world.up(child, CHILD);
        let answer = || parent.script.sent("answer").into_iter().next();
        let answer = until("what came of it", answer).await;
        assert_eq!(
            (&answer["id"], &answer["decision"]),
            (&json!("7"), &json!("allow"))
        );
        assert_eq!(is_starting(&start_card(&parent).await), is_told);
        parent.script.line(json!({
            "type": "answered", "id": "7", "decision": "allow", "label": answer["label"],
        }));
        let CardAsk::SubSession { session: named, .. } = start_card(&parent).await.ask else {
            panic!("a start card");
        };
        let session = if is_told { CHILD.to_owned() } else { session };
        assert_eq!(named, Some(session));
    }
}

/// One that ends before it runs: the answer to its start says so, once, and nothing of it stays.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_that_never_came_up_is_told_of_once() {
    for (own, other) in [(Codex, Claude), (Claude, Codex)] {
        let world = World::with(&[Claude, Codex]);
        let parent = world.open(own, PARENT, None).await;
        let ask = "Hand the login page to the other one";
        parent.is_told_by_the_person(world.rules(), ask).await;
        let ends = |live: Arc<Live>| {
            let script = world.runners.conversation(&live.host.id);
            script.expect("its script").ended();
            live
        };
        let (told, child) = world.starts_one(&parent, Some(other), ends).await;
        assert_eq!(told.decision, Decision::Deny, "{told:?}");
        let is_gone = || (!world.service.runs_in(&child.host.id)).then_some(());
        until("its end", is_gone).await;
        parent.ends_its_turn("It could not start.");
        tokio::time::sleep(A_WHILE).await;
        assert!(world.waiting(&parent).is_empty());
        assert!(parent.script.sent("fill_prompt").is_empty());
    }
}

/// The person stops a turn of it, or closes it in the middle of one: the other is told at once,
/// and by whom. Of one with the same agent it hears what it always did, and nothing of a close.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_that_is_stopped_or_closed_in_a_turn_is_told_of_at_once() {
    for (own, other) in [(Codex, Claude), (Claude, Codex), (Claude, Claude)] {
        let world = World::with(&[Claude, Codex]);
        let parent = world.open(own, PARENT, None).await;
        let child = world.open(other, CHILD, Some(PARENT)).await;
        let whose = if own == other {
            String::new()
        } else {
            format!(", with {},", other.name())
        };
        child
            .is_told_by_the_person(world.rules(), "The tests first")
            .await;
        child.script.line(event(
            json!({"kind": "turn_end", "turn": "t1", "reason": "aborted", "detail": ""}),
        ));
        let report = parent.takes("before it finished").await;
        let by = if own == other { "" } else { " by the person" };
        let said = format!("(id {CHILD}){whose} was stopped{by} before it finished.");
        assert!(report.contains(&said), "{report}");
        parent.ends_its_turn("I wait for you.");

        child
            .is_told_by_the_person(world.rules(), "Now the login page")
            .await;
        child.script.account_stopping();
        if own == other {
            tokio::time::sleep(A_WHILE).await;
            assert!(world.waiting(&parent).is_empty());
            continue;
        }
        let report = parent.takes("was closed").await;
        let said = format!("(id {CHILD}){whose} was closed before it finished; once the person");
        assert!(report.contains(&said), "{report}");
    }
}

/// The two may go on, but the other was closed since: what was held waits for it, and what
/// started it hears so rather than nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn going_on_with_one_that_was_closed_says_that_its_message_waits() {
    for (own, other, is_listed) in [(Codex, Claude, true), (Claude, Codex, false)] {
        let world = World::with(&[Claude, Codex]);
        let parent = world.open(own, PARENT, None).await;
        let child = world.opens_again(other, CHILD).await;
        world.after_ten(&parent, &child).await;
        assert_eq!(world.goes(&parent, &child, "the eleventh"), Fate::Held);
        let card = world.card_in(&parent).await;
        child.script.account_stopping();
        if !is_listed {
            world.puts_away(&child).await;
        }

        let done = world.presses(&parent, &card.id, Some("继续"), None).await;
        assert_eq!(done, Ok(ChatCommandResult::Done));
        let waiting = world.waiting(&parent);
        let [Parcel::Message { text }] = waiting.as_slice() else {
            panic!("{waiting:?}");
        };
        let said = format!(
            "(id {CHILD}), with {}, is closed, so what you sent it last waits:",
            other.name()
        );
        assert!(text.starts_with("[Sub-session update]"), "{text}");
        assert!(text.contains(&said), "{text}");

        // It goes in once the person opens it again.
        if is_listed {
            world.puts_away(&child).await;
        }
        let again = world.opens_again(other, CHILD).await;
        again.takes("the eleventh").await;
    }
}

/// What waits for one that only just started is kept under the id it goes by, whichever it is.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_waits_for_one_goes_along_to_the_id_its_server_gives_it() {
    let world = World::with(&[Claude, Codex]);
    let _parent = world.open(Claude, PARENT, None).await;
    let folder = world.dir.path().join("data/sub_sessions");
    let message = |text: &str| Parcel::Message {
        text: text.to_owned(),
    };
    let live = world.runs(Codex, started(OTHER_CHILD), Some(PARENT)).await;
    let stand_in = live.chat().session;
    assert!(delivery::post(world.rules(), &live, message("First")));
    assert_eq!(outbox::load(&folder, &stand_in), [message("First")]);

    let child = world.up(live, CHILD);
    child.starts_a_turn();
    let is_named = || (child.live.chat().session == CHILD).then_some(());
    until("its id", is_named).await;
    assert!(delivery::post(
        world.rules(),
        &child.live,
        message("Second")
    ));
    assert!(outbox::load(&folder, &stand_in).is_empty());
    let waits = [message("First"), message("Second")];
    assert_eq!(outbox::load(&folder, CHILD), waits);
}

fn deleted(session: &str) -> HashSet<String> {
    HashSet::from([session.to_owned()])
}

/// The sub-sessions that something is kept of for the conversation `session`.
fn kept_for(world: &World, session: &str) -> Vec<String> {
    let folder = world.dir.path().join("data/sub_sessions/exchanges");
    pairs::load(&folder, session).into_keys().collect()
}

/// What was held for a sub-session goes with it, and the card that asks about it; what its other
/// ones have stays.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_was_held_for_one_goes_with_it_once_it_is_deleted() {
    let world = World::with(&[Claude, Codex]);
    let parent = world.open(Claude, PARENT, None).await;
    let child = world.opens_again(Codex, CHILD).await;
    let other = world.opens_again(Codex, OTHER_CHILD).await;
    world.after_ten(&parent, &child).await;
    assert_eq!(world.goes(&parent, &child, "the eleventh"), Fate::Held);
    assert_eq!(world.goes(&parent, &other, "Hello"), Fate::Sent);
    let card = world.card_in(&parent).await;
    assert_eq!(kept_for(&world, PARENT), [CHILD, OTHER_CHILD]);

    // It goes on under its id after a `/clear`: only the conversation before that is gone.
    world.rules().deleted(&deleted(CHILD));
    assert_eq!(kept_for(&world, PARENT), [CHILD, OTHER_CHILD]);

    child.script.account_stopping();
    world.puts_away(&child).await;
    world.rules().deleted(&deleted(CHILD));
    assert_eq!(kept_for(&world, PARENT), [OTHER_CHILD]);
    let deadline = tokio::time::Instant::now() + PATIENCE;
    loop {
        let item = parent.live.runner.item(card.id.clone()).await;
        let item = item.expect("it runs").expect("the card");
        if *state_of(&item) == CardState::Cancelled {
            break;
        }
        assert!(tokio::time::Instant::now() < deadline, "the card goes too");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// The same of those that are open nowhere, whose files alone tell of them.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_is_on_disk_goes_with_the_conversations_that_are_deleted() {
    const ABOVE: &str = "3f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";
    let world = World::with(&[Claude, Codex]);
    let folder = world.dir.path().join("data/sub_sessions");
    let pair = pairs::Pair {
        count: 4,
        ..pairs::Pair::default()
    };
    let of = |ids: &[&str]| -> pairs::Pairs {
        let ids = ids.iter();
        ids.map(|id| ((*id).to_owned(), pair.clone())).collect()
    };
    let waits = [Parcel::Message {
        text: "And the logout?".to_owned(),
    }];
    for session in [PARENT, CHILD] {
        outbox::save(&folder, session, &waits);
    }
    pairs::save(&folder.join("exchanges"), PARENT, &of(&[CHILD]));
    pairs::save(
        &folder.join("exchanges"),
        ABOVE,
        &of(&[PARENT, OTHER_CHILD]),
    );

    world.rules().deleted(&deleted(PARENT));
    assert!(outbox::load(&folder, PARENT).is_empty());
    assert!(kept_for(&world, PARENT).is_empty());
    assert_eq!(kept_for(&world, ABOVE), [OTHER_CHILD]);
    assert_eq!(outbox::load(&folder, CHILD), waits, "none of its");

    world.rules().all_deleted();
    assert!(!folder.exists());
    world.rules().all_deleted();
}
