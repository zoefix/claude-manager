//! A phone of the second contract version doing more in a conversation, the whole way
//! (`remote.md`, 第二期契約, P2): files to mention from the conversation's bridge, going back
//! to a message of its own conversation with a copy of Claude Code's record taken up as a new
//! conversation, the old one ended, and the copy ended in turn; going back where the computer has
//! the conversation open refused while going on beside it and copying all of it start new ones;
//! a new conversation in a worktree; and a project's worktrees listed and removed through the
//! bridge of a conversation that runs in it.

use cm_proto::chat::{ChatItemsQuery, ChatRef, ItemBody};
use cm_proto::method;
use cm_remote::api::{ApiError, OpenPlace};
use serde_json::{Value, json};

use crate::real_plugin::allow_full_access;
use crate::resumed::{host_of, no_claude, phone_starts};
use crate::rewound::{labels, name, pin};
use crate::served::eventually;
use crate::setup::{Computer, PhoneLink};
use crate::support::{event, file_until};

const REF: &str = "00000000-0000-4000-8000-0000000000a1";
pub const COPY: &str = "0bad0000-1111-4222-8333-444455556666";
/// What Claude Code calls a copy it makes itself.
const FORK: &str = "0bad0000-1111-4222-8333-444455557777";

/// The phone asks for all the second contract version lets it do in a conversation.
pub async fn declare(phone: &mut PhoneLink) {
    let info = phone
        .call(
            "computer.get",
            json!({"chat": {"protocol": 1, "capabilities": [
                "images", "queue", "planModes", "fullAccess", "itemText", "history",
                "slashCommands", "skipQuestions", "retry", "unqueueDrop", "effort",
                "worktreeStart"]}}),
        )
        .await
        .unwrap();
    let given = info["chat"]["capabilities"].as_array().unwrap();
    assert!(given.contains(&json!("worktreeStart")), "{info}");
}

/// The person's message `text` in `chat` gets its record id, as the plugin says once Claude
/// Code wrote it; the computer's own view of the conversation shows it.
pub async fn recorded(computer: &Computer, host: &str, chat: &Value, text: &str) {
    computer.served.run.say(
        host,
        &[event(json!({"kind": "user_ref", "ref": REF, "text": text}))],
    );
    let chat: ChatRef = serde_json::from_value(chat.clone()).unwrap();
    let app = &computer.served.app;
    eventually(|| {
        let chat = chat.clone();
        async move {
            let page = app
                .call::<method::ChatItems>(ChatItemsQuery {
                    chat,
                    cursor: format!("o{}", u64::MAX),
                    limit: None,
                })
                .await
                .unwrap();
            page.items.iter().any(|item| {
                matches!(&item.body, ItemBody::User { reference: Some(at), .. } if at == REF)
            })
        }
    })
    .await;
}

/// The id of the item of `kind` that says `text`, as the phone reads it.
async fn item_id(phone: &mut PhoneLink, chat: &Value, kind: &str, text: &str) -> String {
    let page = phone
        .call(
            "chat.items",
            json!({"chat": chat, "cursor": format!("o{}", u64::MAX)}),
        )
        .await
        .unwrap();
    let item = page["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["body"]["kind"] == kind && item["body"]["text"] == text)
        .unwrap_or_else(|| panic!("no {kind} {text}: {page}"));
    assert!(item["body"].get("ref").is_none(), "never a message's ref");
    item["id"].as_str().unwrap().to_owned()
}

/// The id of the person's message `text` as the phone reads it.
pub async fn message_id(phone: &mut PhoneLink, chat: &Value, text: &str) -> String {
    item_id(phone, chat, "user", text).await
}

/// Answers the bridge of `host` its first question of `kind` with `answer`, given its id.
pub async fn answer_bridge(computer: &Computer, host: &str, kind: &str, answer: Value) -> Value {
    answer_nth(computer, host, kind, 1, answer).await
}

/// Answers the bridge of `host` its `nth` question of `kind`, once it is asked.
pub async fn answer_nth(
    computer: &Computer,
    host: &str,
    kind: &str,
    nth: usize,
    answer: Value,
) -> Value {
    let bridge = computer.served.run.bridge(host);
    let of_kind = |commands: &[Value]| -> Vec<Value> {
        commands
            .iter()
            .filter(|command| command["type"] == kind)
            .cloned()
            .collect()
    };
    let bytes = file_until(&bridge.join("commands.jsonl"), |bytes| {
        of_kind(&crate::support::parse_lines(bytes)).len() >= nth
    })
    .await;
    let asked = of_kind(&crate::support::parse_lines(&bytes))[nth - 1].clone();
    let mut answer = answer;
    answer["requestId"] = asked["requestId"].clone();
    computer.served.run.say(host, &[answer]);
    asked
}

/// The `run`th Claude Code's arguments.
async fn args_of(computer: &Computer, run: u32) -> Vec<String> {
    let bytes = file_until(
        &computer.served.run.ctl_file(&format!("claude-{run}.args")),
        |bytes| !bytes.is_empty(),
    )
    .await;
    serde_json::from_slice(&bytes).unwrap()
}

fn flag(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|arg| arg == name)
        .and_then(|at| args.get(at + 1).cloned())
}

async fn hosts(computer: &Computer) -> Vec<String> {
    computer
        .served
        .run
        .hosts()
        .await
        .into_iter()
        .map(|host| host.id)
        .collect()
}

/// The plugin of the `run`th Claude Code, which comes up in a host that none of `known` is, says
/// that it runs `session`.
async fn comes_up(computer: &Computer, known: &[String], run: u32, session: &str) {
    let is_new = |host: &String| !known.contains(host);
    eventually(|| async { hosts(computer).await.iter().any(is_new) }).await;
    let made = hosts(computer).await.into_iter().find(is_new).unwrap();
    computer.served.hello(&made, run, session).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_phone_goes_back_in_its_own_conversation_and_ends_the_copy() {
    let mut computer = Computer::start().await;
    let mut phone = computer.pair().await;
    allow_full_access(&computer, &phone).await;
    let (host, chat) = phone_starts(&computer, &mut phone, None).await;
    declare(&mut phone).await;
    recorded(&computer, &host, &chat, "start from the phone").await;

    // Files to mention, from the conversation's own bridge.
    let files = json!({"type": "files", "isPartial": false, "entries": [
        {"path": "src/", "isDir": true}, {"path": "src/login.rs", "isDir": false},
        {"path": "notes#1.md", "isDir": false}]});
    let (listed, asked) = tokio::join!(
        phone.call("chat.files", json!({"chat": chat, "query": "src"})),
        answer_bridge(&computer, &host, "list_files", files)
    );
    assert_eq!(listed.unwrap()["files"], json!(["src/", "src/login.rs"]));
    assert_eq!(asked["query"], "src");
    assert_eq!(asked["limit"], 24);

    // Going back to the message: the record copied before it, taken up as a new conversation,
    // the message back as the draft, the old conversation ended.
    let from = message_id(&mut phone, &chat, "start from the phone").await;
    let copied = json!({"type": "session_copied", "id": COPY,
        "prompt": "start from the phone", "images": 0});
    let (branched, asked) = tokio::join!(
        phone.call(
            "chat.branch",
            json!({"chat": chat, "key": "b1", "kind": "rewind", "from": from})
        ),
        answer_bridge(&computer, &host, "copy_session", copied)
    );
    let branched = branched.unwrap();
    assert_eq!(asked["at"], REF);
    assert_eq!(asked["mode"], "before");
    assert_eq!(branched["chat"]["session"], COPY);
    assert_eq!(branched["draft"]["text"], "start from the phone");
    assert_eq!(branched["mode"], "default");
    let args = args_of(&computer, 2).await;
    assert_eq!(flag(&args, "--resume").as_deref(), Some(COPY), "{args:?}");
    let copy = host_of(&computer, COPY).await;
    assert_eq!(copy.record.0, json!({"madeFor": "phone"}));
    eventually(|| async { !hosts(&computer).await.contains(&host) }).await;

    // The copy ends from the phone; its record stays for later.
    phone
        .call("chat.end", json!({"chat": branched["chat"], "key": "e1"}))
        .await
        .unwrap();
    eventually(|| async { !hosts(&computer).await.contains(&copy.id) }).await;
    computer.served.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn where_the_computer_has_it_open_going_back_is_refused_and_copies_go_beside_it() {
    let mut computer = Computer::start().await;
    let mut phone = computer.pair().await;
    allow_full_access(&computer, &phone).await;
    declare(&mut phone).await;
    let (host, started) = computer.served.start_chat(json!({})).await;
    let session = started.chat.session.clone();
    computer.served.hello(&host, 1, &session).await;
    let chat = serde_json::to_value(&started.chat).unwrap();
    computer.served.run.say(
        &host,
        &[
            event(json!({"kind": "turn_start", "turn": "t1", "session": session})),
            event(
                json!({"kind": "user", "text": "fix the login page", "origin": "composer", "images": 0}),
            ),
            event(json!({"kind": "text", "turn": "t1", "block": "b1", "text": "Fixed."})),
            event(json!({"kind": "turn_end", "turn": "t1", "reason": "end_turn", "detail": ""})),
        ],
    );
    recorded(&computer, &host, &chat, "fix the login page").await;
    let from = message_id(&mut phone, &chat, "fix the login page").await;
    name(&computer, &session, "The login page").await;
    pin(&computer, &session).await;
    let before = labels(&computer).await;

    assert_eq!(
        phone
            .call(
                "chat.branch",
                json!({"chat": chat, "key": "b1", "kind": "rewind", "from": from})
            )
            .await,
        Err(ApiError::ChatOpen {
            place: OpenPlace::ThisComputer,
            account: None
        })
    );
    assert_eq!(
        phone
            .call("chat.end", json!({"chat": chat, "key": "e1"}))
            .await,
        Err(ApiError::ChatOpen {
            place: OpenPlace::ThisComputer,
            account: None
        })
    );

    // From Claude's last reply: all of it, with no draft.
    let reply = item_id(&mut phone, &chat, "assistant", "Fixed.").await;
    let copied = json!({"type": "session_copied", "id": COPY, "prompt": "", "images": 0});
    let (forked, asked) = tokio::join!(
        phone.call(
            "chat.branch",
            json!({"chat": chat, "key": "b2", "kind": "fork", "from": reply})
        ),
        answer_bridge(&computer, &host, "copy_session", copied)
    );
    assert_eq!(asked["id"], session.as_str());
    assert_eq!(asked["mode"], "all");
    assert!(asked["at"].is_null(), "{asked}");
    let forked = forked.unwrap();
    assert_eq!(forked["chat"]["session"], COPY);
    assert!(forked.get("draft").is_none(), "{forked}");
    assert_eq!(
        flag(&args_of(&computer, 2).await, "--resume").as_deref(),
        Some(COPY)
    );

    let duplicate = json!({"chat": chat, "key": "b3", "kind": "duplicate"});
    let known = hosts(&computer).await;
    let (duplicated, ()) = tokio::join!(
        phone.call("chat.branch", duplicate.clone()),
        comes_up(&computer, &known, 3, FORK)
    );
    let duplicated = duplicated.unwrap();
    assert!(duplicated.get("draft").is_none());
    let args = args_of(&computer, 3).await;
    assert_eq!(flag(&args, "--resume").as_deref(), Some(session.as_str()));
    assert!(args.iter().any(|arg| arg == "--fork-session"), "{args:?}");
    // It is told what the copy goes by for good, and so again where the answer was lost.
    assert_eq!(duplicated["chat"]["session"], FORK);
    let again = phone.call("chat.branch", duplicate).await.unwrap();
    assert_eq!(again, duplicated);
    no_claude(&computer, 4);
    assert!(
        hosts(&computer).await.contains(&host),
        "the conversation open on the computer is not touched"
    );
    assert_eq!(
        labels(&computer).await,
        before,
        "nor is its name or its pin, and the copies beside it get neither"
    );
    computer.served.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_new_conversation_starts_in_a_worktree_and_one_is_removed_through_the_project() {
    let mut computer = Computer::start().await;
    let mut phone = computer.pair().await;
    allow_full_access(&computer, &phone).await;
    let project = computer.served.run.project.path().to_owned();
    std::fs::create_dir(project.join(".git")).unwrap();
    let described = phone
        .call(
            "computer.get",
            json!({"chat": {"protocol": 1, "capabilities": [
            "worktreeStart"]}}),
        )
        .await
        .unwrap();
    let account = described["accounts"][0]["id"].clone();
    let folders = phone
        .call("folder.list", json!({"account": account}))
        .await
        .unwrap();
    let start = json!({"account": account, "folder": folders["folders"][0]["id"],
        "key": "w-start", "text": "fix it", "worktree": {"name": "fix-login", "base": "head"}});
    let started = phone.call("chat.start", start).await.unwrap();
    let args = args_of(&computer, 1).await;
    assert_eq!(flag(&args, "--worktree").as_deref(), Some("fix-login"));
    let settings = flag(&args, "--settings").unwrap();
    assert!(settings.contains(r#""baseRef":"head""#), "{settings}");
    let host = started["host"].as_str().unwrap().to_owned();
    let session = started["chat"]["session"].as_str().unwrap().to_owned();
    computer.served.hello(&host, 1, &session).await;

    // The project's worktrees, through the conversation that runs in it.
    let list = phone
        .call("list.get", json!({"account": account, "background": true}))
        .await
        .unwrap();
    let project_id = list["projects"][0]["id"].clone();
    let path = format!("{}/.claude/worktrees/old", project.display());
    let rows = json!({"type": "worktree_list", "isPartial": false, "worktrees": [
        {"path": path, "name": "old", "branch": "worktree-old", "changes": null, "ahead": null,
         "lastActiveAt": 1_800_000_000_000_u64, "session": null, "isBusy": false,
         "isLocked": false}]});
    let (listed, _) = tokio::join!(
        phone.call(
            "worktree.list",
            json!({"account": account, "project": project_id})
        ),
        answer_bridge(&computer, &host, "list_worktrees", rows.clone())
    );
    let listed = listed.unwrap();
    assert_eq!(listed["worktrees"][0]["name"], "old");
    assert!(
        !listed.to_string().contains(&*project.to_string_lossy()),
        "{listed}"
    );
    let id = listed["worktrees"][0]["id"].clone();

    let status = json!({"type": "worktree_status", "path": path, "worktree": {
        "path": path, "name": "old", "branch": "worktree-old", "isManaged": true,
        "changes": 0, "insertions": 0, "deletions": 0, "ahead": 0}});
    let removed = json!({"type": "worktree_removed", "ok": true, "reason": "",
        "isBranchDeleted": true});
    let answers = async {
        answer_nth(&computer, &host, "list_worktrees", 2, rows).await;
        answer_bridge(&computer, &host, "worktree_status", status).await;
        answer_bridge(&computer, &host, "worktree_remove", removed).await
    };
    let (gone, asked) = tokio::join!(
        phone.call(
            "worktree.remove",
            json!({"account": account, "worktree": id, "key": "r1", "confirm": true})
        ),
        answers
    );
    assert_eq!(gone.unwrap(), json!({"outcome": "removed"}));
    assert_eq!(asked["path"], path.as_str());
    assert_eq!(asked["force"], false);
    computer.served.stop().await;
}
