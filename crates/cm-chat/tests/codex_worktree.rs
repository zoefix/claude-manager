//! Where a conversation works: a worktree the relay makes or opens for it before it begins, the
//! folder one that is taken up was in, and the tab's once that is gone.

mod codex_bed;

use cm_chat::codex::{CodexFact, CodexRefusal, CodexStart};
use cm_chat::conversation::PersonMessages;
use cm_chat_proto::desktop::DesktopWorktreeBase;
use cm_chat_proto::{ItemBody, WorktreeChange};
use codex_bed::past::{over, said, turn};
use codex_bed::{Bed, GONE, MAIN, SUB, config, opened, words};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

const TURN: &str = "turn-0000000000000001";
const TREE: &str = "/work/.claude/worktrees/fix-login";

fn begins(start: CodexStart) -> Bed {
    let mut bed = Bed::with(config(start, PersonMessages::AfterTurn));
    bed.fact(CodexFact::RelayOpened);
    bed
}

fn fork() -> CodexStart {
    CodexStart::Fork {
        thread: SUB.to_owned(),
        before_turn: None,
    }
}

fn resume() -> CodexStart {
    CodexStart::Resume {
        thread: MAIN.to_owned(),
    }
}

/// What the relay says once it has made the worktree, or found it there.
fn makes_worktree(bed: &mut Bed) {
    bed.hear(json!({
        "type": "worktree_opened",
        "path": TREE,
        "name": "fix-login",
        "change": "created",
        "branch": "worktree-fix-login",
        "base": "fresh",
        "defaultBranch": "main",
    }));
}

fn opens_worktree(bed: &mut Bed) {
    bed.hear(json!({
        "type": "worktree_opened",
        "path": TREE,
        "name": "fix-login",
        "change": "opened",
        "branch": "worktree-fix-login",
        "base": null,
        "defaultBranch": null,
    }));
}

fn ready(bed: &mut Bed) {
    bed.hear(json!({ "type": "ready", "version": "0.180.0" }));
}

fn opened_in(thread: &str, folder: &str, turns: Option<Value>) -> Value {
    let mut answer = opened(thread, "idle", turns);
    answer["cwd"] = json!(folder);
    answer
}

fn folder(bed: &Bed) -> String {
    let shown = bed.conversation.snapshot().cwd;
    let desktop = bed.conversation.chat_desktop();
    assert_eq!(desktop.session_cwd.as_ref(), Some(&shown));
    shown
}

#[test]
fn a_new_conversation_begins_in_the_worktree_made_for_it() {
    let mut bed = begins(CodexStart::New);
    bed.hear(json!({ "type": "worktree_opening" }));
    assert_eq!(folder(&bed), "/work");
    let revision = bed.conversation.desktop_revision();
    makes_worktree(&mut bed);
    assert_eq!(folder(&bed), TREE);
    assert!(bed.conversation.desktop_revision() > revision);
    assert!(bed.has_nothing_to_send());
    ready(&mut bed);
    let asked = bed.answer("thread/start", opened_in(MAIN, TREE, None));
    assert_eq!(asked["cwd"], TREE);
    bed.runs("hello", TURN);
    assert_eq!(folder(&bed), TREE);
    let created = ItemBody::Worktree {
        change: WorktreeChange::Created,
        name: "fix-login".to_owned(),
        branch: Some("worktree-fix-login".to_owned()),
        base: Some(DesktopWorktreeBase::Fresh),
        default_branch: Some("main".to_owned()),
    };
    assert_eq!(bed.items()[0].body, created);

    // The server lost it before a turn of it was heard: the next one begins there, too.
    let mut bed = begins(CodexStart::New);
    makes_worktree(&mut bed);
    ready(&mut bed);
    bed.answer("thread/start", opened_in(MAIN, TREE, None));
    bed.connect();
    assert_eq!(bed.refuse("thread/resume", GONE).get("cwd"), None);
    let (_, asked) = bed.asked("thread/start");
    assert_eq!(asked["cwd"], TREE);
}

/// A runner that follows another opens the worktree once more, over the same log.
#[test]
fn it_says_once_that_it_began_in_a_worktree() {
    let mut bed = begins(CodexStart::New);
    opens_worktree(&mut bed);
    opens_worktree(&mut bed);
    let rows: Vec<ItemBody> = bed.items().into_iter().map(|item| item.body).collect();
    let opened = ItemBody::Worktree {
        change: WorktreeChange::Opened,
        name: "fix-login".to_owned(),
        branch: Some("worktree-fix-login".to_owned()),
        base: None,
        default_branch: None,
    };
    assert_eq!(rows, [opened]);
}

#[test]
fn a_large_worktree_may_take_minutes() {
    const MINUTE: i64 = 60_000;
    let mut bed = begins(CodexStart::New);
    bed.hear(json!({ "type": "worktree_opening" }));
    bed.wait(16 * MINUTE);
    assert!(!bed.conversation.is_ended());
    makes_worktree(&mut bed);
    // From here on the server has as long as ever.
    bed.wait(MINUTE);
    assert!(!bed.conversation.is_ended());
    bed.wait(2 * MINUTE);
    let failed = Some(CodexRefusal::ServerFailed(String::new()));
    assert_eq!(bed.conversation.refusal(), failed);

    // The relay itself gives up sooner.
    let mut bed = begins(CodexStart::New);
    bed.hear(json!({ "type": "worktree_opening" }));
    bed.wait(20 * MINUTE);
    let slow = CodexRefusal::Worktree {
        why: "slow".to_owned(),
        said: None,
    };
    assert_eq!(bed.conversation.refusal(), Some(slow));
    assert!(bed.is_closed);
}

#[test]
fn without_its_worktree_a_conversation_does_not_begin() {
    for git in [Some("fatal: could not create a directory"), None] {
        let mut bed = begins(CodexStart::New);
        bed.hear(json!({ "type": "worktree_opening" }));
        bed.hear(
            json!({ "type": "failed", "reason": "worktree", "message": "failed", "said": git }),
        );
        let refusal = Some(CodexRefusal::Worktree {
            why: "failed".to_owned(),
            said: git.map(str::to_owned),
        });
        assert_eq!(bed.conversation.refusal(), refusal);
        assert!(bed.is_closed && bed.conversation.is_ended());
        assert!(!bed.is_asked("thread/start"));
    }
}

/// Told a folder, a server that had unloaded the conversation would move it there.
#[test]
fn one_that_is_taken_up_stays_in_its_worktree() {
    let unheard = CodexStart::Unheard {
        thread: MAIN.to_owned(),
    };
    for start in [resume(), unheard] {
        let mut bed = begins(start);
        ready(&mut bed);
        let asked = bed.answer("thread/resume", opened_in(MAIN, TREE, Some(json!([]))));
        assert_eq!(asked.get("cwd"), None);
        assert_eq!(folder(&bed), TREE);
        assert_eq!(bed.kinds(), Vec::<String>::new());
        bed.send("hello");
        let (_, asked) = bed.asked("turn/start");
        assert_eq!(asked.get("cwd"), None);
    }
}

#[test]
fn a_copy_stays_beside_the_original_unless_a_worktree_is_chosen_for_it() {
    let mut bed = begins(fork());
    ready(&mut bed);
    let asked = bed.answer("thread/fork", opened_in(MAIN, TREE, None));
    assert_eq!(asked.get("cwd"), None);
    assert_eq!(folder(&bed), TREE);

    let mut bed = begins(fork());
    opens_worktree(&mut bed);
    ready(&mut bed);
    let asked = bed.answer("thread/fork", opened_in(MAIN, TREE, None));
    assert_eq!(asked["cwd"], TREE);
}

/// The server would go on naming the folder that is gone, and every command would fail there.
#[test]
fn one_whose_worktree_is_gone_goes_on_in_the_tabs_folder() {
    let past = || {
        let items = json!([
            said("item-1", "key-0", "hello"),
            over(words("msg_0000000000000001", "Hi there"))
        ]);
        Some(json!([turn(TURN, "completed", Some(1_799_999_990), items)]))
    };
    let mut bed = begins(resume());
    ready(&mut bed);
    bed.hear(json!({ "type": "folder_gone" }));
    bed.answer("thread/resume", opened_in(MAIN, TREE, past()));
    assert_eq!(folder(&bed), "/work");
    let left = ItemBody::Worktree {
        change: WorktreeChange::Left,
        name: "fix-login".to_owned(),
        branch: None,
        base: None,
        default_branch: None,
    };
    assert_eq!(bed.items().pop().map(|item| item.body), Some(left));
    let shown = bed.kinds();

    // Said once, though the server names the old folder until a turn has told it better.
    bed.connect();
    bed.hear(json!({ "type": "folder_gone" }));
    bed.answer("thread/resume", opened_in(MAIN, TREE, past()));
    assert_eq!(bed.kinds(), shown);
    bed.send("go on");
    let (_, asked) = bed.asked("turn/start");
    assert_eq!(asked["cwd"], "/work");

    bed.connect();
    bed.answer("thread/resume", opened_in(MAIN, "/work", past()));
    assert_eq!(folder(&bed), "/work");
}

/// The server would have the reviewer work in the folder that is gone.
#[test]
fn a_review_is_told_where_the_conversation_goes_on() {
    let mut bed = begins(resume());
    ready(&mut bed);
    bed.hear(json!({ "type": "folder_gone" }));
    bed.answer("thread/resume", opened_in(MAIN, TREE, None));
    bed.send("/review");
    let asked = bed.answer("thread/settings/update", json!({}));
    assert_eq!(asked["cwd"], "/work");
    assert!(bed.is_asked("review/start"));
}

/// A repository can have skills of its own.
#[test]
fn the_skills_are_those_of_the_folder_it_works_in() {
    let mut bed = begins(CodexStart::New);
    makes_worktree(&mut bed);
    ready(&mut bed);
    bed.answer("thread/start", opened_in(MAIN, TREE, None));
    assert_eq!(*bed.skills_asked_in(), json!([TREE]));
}

#[test]
fn a_folder_that_is_gone_and_was_no_worktree_is_left_without_a_word() {
    let mut bed = begins(resume());
    ready(&mut bed);
    bed.hear(json!({ "type": "folder_gone" }));
    bed.answer("thread/resume", opened_in(MAIN, "/moved/app", None));
    assert_eq!(folder(&bed), "/work");
    assert_eq!(bed.kinds(), Vec::<String>::new());
    bed.send("hello");
    let (_, asked) = bed.asked("turn/start");
    assert_eq!(asked["cwd"], "/work");
}

/// The server has a conversation nobody said anything in, in a worktree that was removed since.
/// The one that was opened instead is where it is to work, and its first row says so.
#[test]
fn one_nobody_spoke_in_goes_on_in_the_worktree_that_took_the_place_of_its_own() {
    let mut bed = begins(CodexStart::Unheard {
        thread: MAIN.to_owned(),
    });
    makes_worktree(&mut bed);
    ready(&mut bed);
    bed.hear(json!({ "type": "folder_gone" }));
    let gone = "/work/.claude/worktrees/calm-river";
    bed.answer("thread/resume", opened_in(MAIN, gone, Some(json!([]))));
    assert_eq!(folder(&bed), TREE);
    assert_eq!(bed.items().len(), 1, "{:?}", bed.kinds());
    bed.send("hello");
    let (_, asked) = bed.asked("turn/start");
    assert_eq!(asked["cwd"], TREE);
}
