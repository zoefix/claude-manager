//! What one with another agent opens with and is told, by which ids it is reached, and what the
//! other is told of those it has.

use cm_chat_proto::PermissionModeId;
use pretty_assertions::assert_eq;

use super::*;

const NOTES: &str = "/home/me/cm/notes/g1";

/// The program of `script` answers what it is asked of its folder, whose repository is as `repo`
/// says, and of the notes folder of its group.
fn answers_of_its_folder(script: &ScriptedConversation, repo: &'static str) {
    let script = script.clone();
    tokio::spawn(async move {
        let mut answered = HashSet::new();
        loop {
            for kind in ["repo_info", "notes_folder"] {
                for asked in script.sent(kind) {
                    let id = asked["requestId"].as_str().expect("an id").to_owned();
                    if !answered.insert(id.clone()) {
                        continue;
                    }
                    let answer = if kind == "repo_info" {
                        json!({"type": kind, "state": repo, "root": "/work/app"})
                    } else {
                        json!({"type": kind, "path": NOTES})
                    };
                    script.answer(&id, answer);
                }
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    });
}

fn asks_for_one_in_a_worktree(agent: Provider) -> Value {
    let mut input = asks_for_one(Some(agent));
    input["worktree"] = json!(true);
    input
}

/// It may do what the one that started it may and no more, while model and effort are its own
/// agent's. It begins in a new worktree where that was asked for, and both know the notes folder.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_opens_in_the_mode_of_the_other_in_a_new_worktree_and_knows_the_notes_folder() {
    for (own, other) in [(Codex, Claude), (Claude, Codex)] {
        let world = World::with(&[Claude, Codex]);
        let parent = world.open(own, PARENT, None).await;
        let mode = PermissionModeId::Plan;
        parent.script.runs_with(mode, "a-model-of-its-own", "high");
        answers_of_its_folder(&parent.script, "ready");
        let ask = "Hand the login page to the other one";
        parent.is_told_by_the_person(world.rules(), ask).await;
        let input = asks_for_one_in_a_worktree(other);
        let gets_going = |live| world.up(live, CHILD);
        let (told, child) = world.starts_from(&parent, input, gets_going).await;
        assert_eq!(told.decision, Decision::Allow, "{told:?}");
        assert_eq!(told.answers["worktree"], true);
        assert_eq!(told.answers["notes"], NOTES);

        let with = child.script.started_with();
        assert_eq!(with["isInNewWorktree"], true);
        assert_eq!(with["mode"], json!(mode));
        assert_eq!(
            (&with["model"], &with["effort"]),
            (&json!(null), &json!(null))
        );
        let brief = child.takes("Fix the login page").await;
        assert!(brief.contains(NOTES), "{brief}");
        let named = || child.script.sent("notes_member").into_iter().next();
        let session = child.live.chat().session;
        assert_eq!(
            until("its notes folder", named).await,
            json!({"type": "notes_member", "group": PARENT, "session": session})
        );
    }
}

/// A worktree comes from a repository with a commit: where there is none, that is said and
/// nothing opens.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn none_opens_in_a_worktree_of_a_folder_without_a_commit() {
    for (own, other) in [(Codex, Claude), (Claude, Codex)] {
        let world = World::with(&[Claude, Codex]);
        let parent = world.open(own, PARENT, None).await;
        answers_of_its_folder(&parent.script, "no_commits");
        let ask = "Hand the login page to the other one";
        parent.is_told_by_the_person(world.rules(), ask).await;
        let input = Some(asks_for_one_in_a_worktree(other));
        let kind = AppRequestKind::StartSession;
        let told = world.rules().call(&parent.live, "c-1", kind, input).await;
        let told = told.expect("an answer");
        assert_eq!(told.decision, Decision::Deny, "{told:?}");
        let card = SubSessionOutcome::of_label(&told.label.expect("for its card"));
        let card = card.expect("what came of it");
        assert_eq!(card.refusal, Some(SubSessionRefusal::Repo));
        assert_eq!(world.service.lives().len(), 1, "nothing opened");
    }
}

/// On Windows Linux has the folder under another name: that one is told, and the other opens it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_folder_of_windows_is_opened_by_its_own_name_and_told_by_that_of_linux() {
    let in_it = "/mnt/cm-host/c/Users/me/app/web";
    for (asked, opened, told_as) in [
        (None, r"C:\Users\me\app", "/mnt/cm-host/c/Users/me/app"),
        (Some(in_it), r"C:\Users\me\app\web", in_it),
    ] {
        let mut world = World::with(&[Claude, Codex]);
        world.folder = r"C:\Users\me\app";
        let parent = world.open(Claude, PARENT, None).await;
        answers_of_its_folder(&parent.script, "ready");
        let ask = "Hand the login page to the other one";
        parent.is_told_by_the_person(world.rules(), ask).await;
        let mut input = asks_for_one(Some(Codex));
        input["folder"] = json!(asked);
        let gets_going = |live| world.up(live, CHILD);
        let (told, child) = world.starts_from(&parent, input, gets_going).await;
        assert_eq!(told.answers["folder"], told_as, "{told:?}");
        assert_eq!(child.live.host.cwd, opened);
        let kind = AppRequestKind::Sessions;
        let listed = world.rules().call(&parent.live, "c-2", kind, None).await;
        let listed = listed.expect("a list").answers;
        assert_eq!(listed["sessions"][0]["folder"], told_as);
    }
}

/// How many there may be is of all of them, whomever they are with.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn those_with_either_agent_are_counted_together() {
    let world = World::with(&[Claude, Codex]);
    let parent = world.open(Claude, PARENT, None).await;
    for nth in 0..model::caps(None).children {
        let agent = if nth % 2 == 0 { Claude } else { Codex };
        let session = uuid::Uuid::new_v4().to_string();
        world.open(agent, &session, Some(PARENT)).await;
    }
    for (call, agent) in [("c-1", Claude), ("c-2", Codex)] {
        let input = Some(asks_for_one(Some(agent)));
        let kind = AppRequestKind::StartSession;
        let told = world.rules().call(&parent.live, call, kind, input).await;
        let told = told.expect("an answer");
        assert_eq!(told.decision, Decision::Deny, "{told:?}");
        let card = SubSessionOutcome::of_label(&told.label.expect("for its card"));
        let card = card.expect("what came of it");
        assert_eq!(card.refusal, Some(SubSessionRefusal::Limit));
    }
}

/// Codex's server names a conversation only once it runs. One that took its time was told to have
/// started under the id it had until then, which reaches it as well.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_is_reached_by_the_id_it_had_before_its_server_named_it() {
    let world = World::with(&[Claude, Codex]);
    let parent = world.open(Claude, PARENT, None).await;
    let live = world.runs(Codex, started(OTHER_CHILD), Some(PARENT)).await;
    let before = live.chat().session;
    let child = world.up(live, CHILD);
    assert_eq!(child.live.chat().session, CHILD);
    assert_ne!(before, CHILD);
    for (call, id) in [("c-1", before.as_str()), ("c-2", CHILD)] {
        let sent = world.sends(&parent, call, id, "Go on").await;
        assert_eq!(sent.decision, Decision::Allow, "{sent:?}");
        assert_eq!(sent.answers["id"], CHILD);
    }
}

/// Its own are listed as they always were; one with another agent says so, and so does the
/// account, with what is in the other's way.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_list_names_the_agent_of_one_with_another_alone() {
    let world = World::with(&[Claude, Codex]);
    let parent = world.open(Codex, PARENT, None).await;
    answers_of_its_folder(&parent.script, "ready");
    let _same = world.open(Codex, OTHER_CHILD, Some(PARENT)).await;
    let _other = world.open(Claude, CHILD, Some(PARENT)).await;
    world.little_is_left_to(&[Codex, Claude]);
    let kind = AppRequestKind::Sessions;
    let listed = world.rules().call(&parent.live, "c-1", kind, None).await;
    let listed = listed.expect("a list").answers;
    let rows = listed["sessions"].as_array().expect("rows");
    let agents: Vec<_> = rows.iter().map(|row| (&row["id"], &row["agent"])).collect();
    let (same, other) = (json!(OTHER_CHILD), json!(CHILD));
    assert_eq!(agents, [(&same, &json!(null)), (&other, &json!("Claude"))]);
    let says = listed["agents"].as_str().expect("whom it has");
    let begins = format!(
        "This account has Claude and Codex. Claude has nearly used up its limits in this account \
         and has room again at {ROOM_AGAIN}."
    );
    assert!(says.starts_with(&begins), "{says}");
    assert!(!says.contains("Codex has"), "it runs with that one: {says}");
}

/// The conversation was let go of, as one nobody looks at is, and is opened again: the card waits
/// in it under the id it had, and so does what it is about.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_card_waits_again_in_a_conversation_that_is_opened_again() {
    let world = World::with(&[Claude, Codex]);
    let parent = world.open(Claude, PARENT, None).await;
    let child = world.open(Codex, CHILD, Some(PARENT)).await;
    world.after_ten(&parent, &child).await;
    assert_eq!(world.goes(&parent, &child, "the eleventh"), Fate::Held);
    let card = world.card_in(&parent).await;
    world.puts_away(&parent).await;

    let again = world.runs(Claude, resumed(PARENT), None).await;
    let again = world.up(again, PARENT);
    assert_eq!(world.card_in(&again).await.id, card.id);
    assert_eq!(world.goes(&again, &child, "the twelfth"), Fate::Held);
    let done = world.presses(&again, &card.id, Some("继续"), None);
    assert_eq!(done.await, Ok(ChatCommandResult::Done));
    assert_eq!(world.waiting(&child).len(), 2);
}
