//! What plugins read: answers and events without what they may not read, heavy answers shared,
//! and the app hearing everything as before (`plugins::checks`).

use std::sync::Arc;
use std::time::Duration;

use cm_model::{Preferences, VoicePreferences};
use cm_plugin_channel::exports::AttachKind;
use cm_plugin_channel::testing::{Delivery, Subscription};
use cm_plugin_channel::{ApiError, ErrorCode, EventMessage};
use cm_proto::{Event, StatusChanged};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use tokio::sync::Notify;

use crate::plugins::host::Host;

use super::fakes::{Run, alice, bob, grant};
use super::samples::{self, has_secret, internal};

fn answered(run: &Run, api: &str, answer: Value) {
    run.host.answer(internal(api), Ok(answer));
}

/// How often the daemon was asked what plugins call `api`.
fn asked(run: &Run, api: &str) -> usize {
    let method = internal(api);
    run.host
        .calls()
        .iter()
        .filter(|(asked, _)| asked == method)
        .count()
}

fn refusal(outcome: Result<Value, ApiError>) -> (ErrorCode, String) {
    let error = outcome.unwrap_err();
    (error.code, error.message)
}

fn read<T: DeserializeOwned>(value: Value) -> T {
    serde_json::from_value(value).unwrap()
}

async fn next_event(subscription: &mut Subscription) -> EventMessage {
    match subscription.next().await {
        Some(Delivery::Event(message)) => message,
        other => panic!("expected an event, got {other:?}"),
    }
}

#[tokio::test(start_paused = true)]
async fn accounts_leave_out_what_install_scripts_printed() {
    let run = Run::start(grant(
        AttachKind::App,
        &["accounts.read", "accounts.control"],
        &[],
    ))
    .await;
    let plugin = &run.plugin;
    answered(&run, "accounts.setAvatar", samples::view_json(alice()));
    answered(&run, "accounts.clearAvatar", samples::view_json(bob()));
    let mut views = vec![
        plugin
            .call("accounts.get", json!({ "instance": "alice" }))
            .await
            .unwrap(),
        plugin
            .call("accounts.setAvatar", json!({ "instance": "alice" }))
            .await
            .unwrap(),
        plugin
            .call("accounts.clearAvatar", json!({ "instance": "bob" }))
            .await
            .unwrap(),
    ];
    let list = plugin.call("accounts.list", Value::Null).await.unwrap();
    views.extend(list.as_array().unwrap().iter().cloned());
    let statuses = [
        plugin
            .call("accounts.start", json!({ "instance": "alice" }))
            .await
            .unwrap(),
        plugin
            .call("accounts.restart", json!({ "instance": "bob" }))
            .await
            .unwrap(),
    ];
    assert_eq!(views.len(), 5);
    let statuses = views.iter().map(|view| &view["status"]).chain(&statuses);
    for status in statuses {
        assert!(!has_secret(status), "{status}");
        assert_eq!(
            status["receiverPlugins"],
            json!([
                { "name": "audit", "state": "failed" },
                { "name": "notes", "state": "installed" },
            ])
        );
    }
}

#[tokio::test(start_paused = true)]
async fn plugins_learn_that_codex_is_signed_in_and_not_whose_sign_in_it_is() {
    let run = Run::start(grant(AttachKind::Account, &["accounts.read"], &[alice()])).await;
    let account = json!({ "instance": "alice" });
    let view = run.plugin.call("accounts.get", account).await.unwrap();
    assert_eq!(
        view["status"]["codex"],
        json!({
            "setup": {"kind": "failed", "error": {
                "code": "codex_not_installed",
                "message": "Codex is not installed in this account",
                "params": {"account": "Work"},
            }},
            "signIn": {"kind": "signedIn", "isKey": false},
        })
    );
}

#[tokio::test(start_paused = true)]
async fn an_account_with_codex_alone_says_so_and_nothing_of_a_claude() {
    let run = Run::start(grant(AttachKind::App, &["accounts.read"], &[])).await;
    let mut alone = samples::view_json(alice());
    alone["instance"]["hasClaude"] = json!(false);
    answered(&run, "accounts.get", alone.clone());
    answered(&run, "accounts.list", json!([alone]));
    let plugin = &run.plugin;
    let account = json!({ "instance": "alice" });
    let view = plugin.call("accounts.get", account).await.unwrap();
    let list = plugin.call("accounts.list", Value::Null).await.unwrap();
    assert_eq!(list, json!([view]));
    assert_eq!(view["instance"]["hasClaude"], json!(false));
    assert_eq!(view["instance"]["hasCodex"], json!(true));
    assert_eq!(view["status"]["codex"]["signIn"]["kind"], json!("signedIn"));
    for of_claude in ["claudeCode", "signedInAs", "engines", "setup"] {
        assert!(view["status"][of_claude].is_null(), "{of_claude}: {view}");
    }
    assert!(!has_secret(&view), "{view}");
}

#[tokio::test(start_paused = true)]
async fn a_quota_leaves_out_which_plan_somebody_pays_codex_for() {
    let run = Run::start(grant(AttachKind::Account, &["accounts.read"], &[alice()])).await;
    let quota = |codex: Value| {
        json!({
            "fiveHour": { "percent": 12, "resetsAt": null }, "weekly": null, "readAt": null,
            "codex": codex,
        })
    };
    let windows = json!([{ "kind": "fiveHour", "percent": 40, "minutes": 300 }]);
    let read = json!({ "windows": windows, "isReached": false, "plan": "SECRET" });
    answered(&run, "accounts.quota", quota(read));
    let account = json!({ "instance": "alice" });
    let told = run.plugin.call("accounts.quota", account).await.unwrap();
    assert_eq!(
        told,
        quota(json!({ "windows": windows, "isReached": false }))
    );
}

#[tokio::test(start_paused = true)]
async fn instructions_are_read_for_the_plugins_own_accounts() {
    let run = Run::start(grant(AttachKind::Account, &["accounts.read"], &[alice()])).await;
    let file = json!({ "path": "/home/me/.claude/CLAUDE.md", "content": "# Notes" });
    answered(&run, "instructions.get", file.clone());
    let read = run
        .plugin
        .call("instructions.get", json!({ "instance": "alice" }))
        .await
        .unwrap();
    assert_eq!(read, file);
    assert_eq!(
        run.host.calls(),
        [(
            internal("instructions.get").to_owned(),
            json!({ "instance": alice().to_string() })
        )]
    );
    let (code, message) = refusal(
        run.plugin
            .call("instructions.get", json!({ "instance": "bob" }))
            .await,
    );
    assert_eq!(code, ErrorCode::Denied);
    assert!(
        message.contains("not attached to that account"),
        "{message}"
    );

    let other = Run::start(grant(AttachKind::App, &["settings"], &[])).await;
    let (code, message) = refusal(
        other
            .plugin
            .call("instructions.get", json!({ "instance": "alice" }))
            .await,
    );
    assert_eq!(code, ErrorCode::Denied);
    assert!(message.contains("accounts.read"), "{message}");
}

#[tokio::test(start_paused = true)]
async fn the_system_status_names_no_folder_and_no_process() {
    let run = Run::start(grant(AttachKind::App, &["settings"], &[])).await;
    answered(&run, "system.status", samples::system_status_json());
    let status = run.plugin.call("system.status", Value::Null).await.unwrap();
    assert!(!has_secret(&status), "{status}");
    assert_eq!(
        [&status["dataDir"], &status["logDir"], &status["pid"]],
        [&json!(""), &json!(""), &json!(0)]
    );
    assert_eq!(
        [&status["daemonVersion"], &status["sessions"]],
        [&json!("0.1.60"), &json!(3)]
    );
}

#[tokio::test(start_paused = true)]
async fn the_doctor_names_no_folder_and_runs_once_a_minute() {
    let run = Run::start(grant(AttachKind::App, &["settings"], &[])).await;
    answered(&run, "system.doctor", samples::doctor_json());
    let checks = run.plugin.call("system.doctor", Value::Null).await.unwrap();
    assert!(!has_secret(&checks), "{checks}");
    assert_eq!(
        checks[0]["params"],
        json!({ "version": "0.1.60", "protocol": "9", "proxyEngine": "installed" })
    );
    assert_eq!(
        [
            &checks[1]["params"],
            &checks[1]["fix"],
            &checks[1]["outcome"]
        ],
        [&json!({ "mode": "755" }), &Value::Null, &json!("insecure")]
    );
    assert_eq!(checks[2]["params"], json!({ "commands": "claude1" }));
    let again = run.plugin.call("system.doctor", Value::Null).await.unwrap();
    assert_eq!((again, asked(&run, "system.doctor")), (checks, 1));
    tokio::time::advance(Duration::from_secs(61)).await;
    run.plugin.call("system.doctor", Value::Null).await.unwrap();
    assert_eq!(asked(&run, "system.doctor"), 2);
}

/// Wherever plugins read the preferences, voice input's are the defaults; all others, and what
/// the app hears, stay as they are.
#[tokio::test(start_paused = true)]
async fn the_preferences_keep_voice_input_to_the_person() {
    let run = Run::start(grant(AttachKind::App, &["settings"], &[])).await;
    let preferences = samples::preferences();
    let expected = serde_json::to_value(Preferences {
        voice: VoicePreferences::default(),
        ..preferences.clone()
    })
    .unwrap();
    assert!(!has_secret(&expected));
    let mut app = run.host.events();
    let mut subscription = run.plugin.subscribe(&["prefs.changed"]).await.unwrap();
    for api in [
        "prefs.get",
        "prefs.update",
        "wallpaper.set",
        "wallpaper.clear",
    ] {
        answered(&run, api, serde_json::to_value(&preferences).unwrap());
        let read = run.plugin.call(api, json!({})).await.unwrap();
        assert_eq!(read, expected, "{api}");
    }
    let changed = Event::PrefsChanged(Box::new(preferences));
    run.host.emit(changed.clone());
    let heard = next_event(&mut subscription).await;
    assert_eq!(heard.name, "prefs.changed");
    assert_eq!(
        serde_json::from_str::<Value>(&heard.json).unwrap(),
        expected
    );
    assert_eq!(app.recv().await.unwrap(), changed);
}

#[tokio::test(start_paused = true)]
async fn disk_usage_is_measured_once_for_everyone_waiting() {
    let run = Run::start(grant(AttachKind::App, &["settings"], &[])).await;
    answered(&run, "system.diskUsage", samples::disk_usage_json());
    let hold = Arc::new(Notify::new());
    *run.host.hold.lock().unwrap() = Some(Arc::clone(&hold));
    let waiting: Vec<_> = (0..3)
        .map(|_| {
            let plugin = Arc::clone(&run.plugin);
            tokio::spawn(async move { plugin.call("system.diskUsage", Value::Null).await })
        })
        .collect();
    while asked(&run, "system.diskUsage") == 0 {
        tokio::task::yield_now().await;
    }
    for _ in 0..10 {
        tokio::task::yield_now().await;
    }
    *run.host.hold.lock().unwrap() = None;
    hold.notify_waiters();
    for call in waiting {
        assert_eq!(call.await.unwrap().unwrap(), samples::disk_usage_json());
    }
    run.plugin
        .call("system.diskUsage", Value::Null)
        .await
        .unwrap();
    assert_eq!(asked(&run, "system.diskUsage"), 1);
    tokio::time::advance(Duration::from_secs(61)).await;
    run.plugin
        .call("system.diskUsage", Value::Null)
        .await
        .unwrap();
    assert_eq!(asked(&run, "system.diskUsage"), 2);
}

#[tokio::test(start_paused = true)]
async fn detected_agents_name_their_programs_only_and_are_shared() {
    let run = Run::start(grant(AttachKind::App, &["crew.read"], &[])).await;
    answered(&run, "team.detectAgents", samples::agents_json());
    let agents = run
        .plugin
        .call("team.detectAgents", Value::Null)
        .await
        .unwrap();
    assert_eq!(
        agents,
        json!([
            { "kind": "codex", "program": "codex", "version": "1.2.0" },
            { "kind": "gemini", "program": "gemini.exe" },
        ])
    );
    run.plugin
        .call("team.detectAgents", Value::Null)
        .await
        .unwrap();
    assert_eq!(asked(&run, "team.detectAgents"), 1);
}

#[tokio::test(start_paused = true)]
async fn crew_workers_and_lineups_leave_out_what_programs_said() {
    let run = Run::start(grant(AttachKind::App, &["crew.read"], &[])).await;
    answered(&run, "crew.workers", json!([samples::worker_json()]));
    answered(&run, "crew.lineups", json!([samples::lineup_json()]));
    let workers = run.plugin.call("crew.workers", Value::Null).await.unwrap();
    let lineups = run
        .plugin
        .call("crew.lineups", json!({ "project": "g1a2b3" }))
        .await
        .unwrap();
    for worker in [&workers[0], &lineups[0]["workers"][0]] {
        assert!(!has_secret(worker), "{worker}");
        assert_eq!(
            [&worker["problem"], &worker["desktop"]["problem"]],
            [&json!("cannot_start"), &json!("signed_out")]
        );
    }
}

#[tokio::test(start_paused = true)]
async fn crew_tasks_leave_out_the_commands_they_run_or_ask_for() {
    let run = Run::start(grant(AttachKind::App, &["crew.read"], &[])).await;
    let task = samples::task_json("t1a2b3");
    answered(&run, "crew.tasks", json!({ "tasks": [task], "total": 1 }));
    let page = run
        .plugin
        .call("crew.tasks", json!({ "project": "g1a2b3" }))
        .await
        .unwrap();
    for task in page["tasks"].as_array().unwrap() {
        assert!(!has_secret(task), "{task}");
        assert_eq!(task["question"]["text"], "May I read the key?");
        assert_eq!(task["question"]["summary"], "Reads one file.");
        assert_eq!(task["activity"]["kind"], "command");
        assert_eq!(task["stop"]["reason"], "exited");
        assert_eq!(task["agents"]["items"][0]["title"], "Check the login form");
        for gone in [
            &task["question"]["command"],
            &task["question"]["script"],
            &task["activity"]["text"],
            &task["stop"]["detail"],
            &task["lastTool"],
            &task["agents"]["items"][0]["now"],
        ] {
            assert_eq!(gone, &Value::Null, "{task}");
        }
    }
}

#[tokio::test(start_paused = true)]
async fn a_tasks_history_keeps_what_was_said_without_commands() {
    let run = Run::start(grant(AttachKind::App, &["crew.read"], &[])).await;
    answered(&run, "crew.taskDetail", samples::detail_json());
    let detail = run
        .plugin
        .call("crew.taskDetail", json!({ "task": "t1a2b3" }))
        .await
        .unwrap();
    assert!(!has_secret(&detail), "{detail}");
    assert_eq!(detail["task"]["question"]["command"], Value::Null);
    let history = detail["history"].as_array().unwrap();
    let whats: Vec<&str> = history
        .iter()
        .map(|event| event["what"].as_str().unwrap())
        .collect();
    assert_eq!(
        whats,
        [
            "messaged", "approved", "denied", "rested", "retried", "stopped"
        ]
    );
    assert_eq!(history[0]["text"], "Use the new form.");
    assert!(history[1..].iter().all(|event| event["text"].is_null()));
    let comment = &detail["reportCard"]["comments"][0];
    assert_eq!(comment["text"], "The form clears on error.");
    assert_eq!(comment["evidence"], Value::Null);
}

#[tokio::test(start_paused = true)]
async fn the_inbox_and_digest_leave_out_commands_waiting_for_the_person() {
    let run = Run::start(grant(AttachKind::App, &["crew.read"], &[])).await;
    answered(&run, "crew.inbox", samples::inbox_json());
    answered(&run, "crew.digest", samples::digest_json());
    let inbox = run
        .plugin
        .call("crew.inbox", json!({ "project": "g1a2b3" }))
        .await
        .unwrap();
    let digest = run
        .plugin
        .call("crew.digest", json!({ "project": "g1a2b3" }))
        .await
        .unwrap();
    for items in [&inbox["items"], &digest["boss"]] {
        assert!(!has_secret(items), "{items}");
        let kinds: Vec<&str> = items
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item["kind"].as_str().unwrap())
            .collect();
        assert_eq!(kinds, ["approval", "hand_in", "question", "rule", "thread"]);
        assert_eq!(items[0]["text"], "Needs the key");
        assert_eq!(items[2]["text"], "Which colour?");
        assert_eq!(items[3]["text"], "To read the data.");
        // The board is not open to plugins: that a thread waits, not what it says.
        let thread = &items[4];
        assert_eq!(thread["text"], Value::Null);
        assert_eq!(
            [&thread["id"], &thread["goal"], &thread["task"]],
            [&json!("h1a2b3"), &json!("o1a2b3"), &json!("t1a2b3")]
        );
    }
}

#[tokio::test(start_paused = true)]
async fn goals_leave_out_their_rules() {
    let run = Run::start(grant(AttachKind::App, &["crew.read", "crew.write"], &[])).await;
    answered(&run, "crew.goals", json!([samples::goal_json()]));
    let goals = run
        .plugin
        .call("crew.goals", json!({ "project": "g1a2b3" }))
        .await
        .unwrap();
    let mut heard = vec![goals[0].clone()];
    for (api, params) in [
        ("crew.stopGoal", json!({ "goal": "o1a2b3" })),
        (
            "crew.dismissAsk",
            json!({ "goal": "o1a2b3", "ask": "k1a2b3" }),
        ),
    ] {
        answered(&run, api, samples::goal_json());
        heard.push(run.plugin.call(api, params).await.unwrap());
    }
    for goal in &heard {
        assert!(!has_secret(goal), "{goal}");
        assert_eq!(goal["title"], "Ship the login page");
        assert_eq!(goal["workBranch"], "release");
        assert_eq!(goal["rules"], Value::Null);
    }
}

#[tokio::test(start_paused = true)]
async fn only_pages_still_shared_are_listed() {
    let run = Run::start(grant(AttachKind::App, &["sharePages"], &[])).await;
    answered(&run, "sharePages.list", samples::share_pages_json());
    let pages = run
        .plugin
        .call("sharePages.list", Value::Null)
        .await
        .unwrap();
    assert!(!has_secret(&pages), "{pages}");
    let ids: Vec<&str> = pages["pages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|page| page["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["p1"]);
    assert_eq!(pages["usage"]["pages"], 3);
}

/// The methods above that tell of every account or of the whole app.
const OF_THE_WHOLE_APP: [(&str, &str); 11] = [
    ("system.status", "settings"),
    ("system.doctor", "settings"),
    ("system.diskUsage", "settings"),
    ("sharePages.list", "sharePages"),
    ("team.detectAgents", "crew.read"),
    ("crew.workers", "crew.read"),
    ("crew.tasks", "crew.read"),
    ("crew.taskDetail", "crew.read"),
    ("crew.inbox", "crew.read"),
    ("crew.digest", "crew.read"),
    ("crew.lineups", "crew.read"),
];

#[tokio::test(start_paused = true)]
async fn plugins_of_accounts_and_plugins_without_the_permission_read_none_of_it() {
    let permissions = ["settings", "sharePages", "crew.read"];
    let of_accounts = Run::start(grant(AttachKind::Account, &permissions, &[alice()])).await;
    let without = Run::start(grant(AttachKind::App, &[], &[])).await;
    for (api, permission) in OF_THE_WHOLE_APP {
        let (code, message) = refusal(of_accounts.plugin.call(api, json!({})).await);
        assert_eq!(code, ErrorCode::Denied, "{api}");
        assert!(
            message.contains("only plugins of the whole app"),
            "{api}: {message}"
        );
        let (code, message) = refusal(without.plugin.call(api, json!({})).await);
        assert_eq!(code, ErrorCode::Denied, "{api}");
        assert!(message.contains(permission), "{api}: {message}");
    }
    assert_eq!(of_accounts.host.calls(), []);
    assert_eq!(without.host.calls(), []);
}

#[tokio::test(start_paused = true)]
async fn events_leave_out_what_plugins_may_not_read_and_the_app_hears_it_all() {
    let run = Run::start(grant(AttachKind::App, &["accounts.read", "crew.read"], &[])).await;
    let mut app = run.host.events();
    let names = [
        "accounts.status",
        "accounts.changed",
        "crew.workers",
        "crew.task",
        "crew.inbox",
        "crew.lineup",
        "crew.goal",
    ];
    let mut subscription = run.plugin.subscribe(&names).await.unwrap();
    let events = [
        Event::InstanceStatus(Box::new(StatusChanged {
            instance: alice(),
            status: read(samples::status_json()),
        })),
        Event::InstanceChanged(Box::new(read(samples::view_json(alice())))),
        Event::CrewWorkers(vec![read(samples::worker_json())]),
        Event::CrewTask(Box::new(read(samples::task_json("t1a2b3")))),
        Event::CrewInbox(Box::new(read(samples::inbox_json()))),
        Event::CrewLineup(Box::new(read(samples::lineup_json()))),
        Event::CrewGoal(Box::new(read(samples::goal_json()))),
    ];
    for event in &events {
        run.host.emit(event.clone());
    }
    for (event, name) in events.iter().zip(names) {
        let heard = next_event(&mut subscription).await;
        assert_eq!(heard.name, name);
        assert!(!heard.json.contains("SECRET"), "{name}: {}", heard.json);
        let whole = app.recv().await.unwrap();
        assert_eq!(&whole, event);
        assert!(serde_json::to_string(&whole).unwrap().contains("SECRET"));
    }
    let heard: Value = {
        run.host.emit(events[3].clone());
        serde_json::from_str(&next_event(&mut subscription).await.json).unwrap()
    };
    assert_eq!(heard["question"]["text"], "May I read the key?");
}

#[tokio::test(start_paused = true)]
async fn plugins_of_accounts_hear_the_status_of_their_accounts_only() {
    let run = Run::start(grant(
        AttachKind::Account,
        &["accounts.read", "crew.read"],
        &[alice()],
    ))
    .await;
    let refused = run.plugin.subscribe(&["crew.task"]).await.err().unwrap();
    assert_eq!(refused.code, ErrorCode::Denied);
    let mut subscription = run.plugin.subscribe(&["accounts.status"]).await.unwrap();
    for instance in [bob(), alice()] {
        run.host.emit(Event::InstanceStatus(Box::new(StatusChanged {
            instance,
            status: read(samples::status_json()),
        })));
    }
    let heard = next_event(&mut subscription).await;
    assert_eq!(heard.account, Some(alice().to_string()));
    assert!(!heard.json.contains("SECRET"), "{}", heard.json);
}

/// A plugin's conversations (`chat::plugin_chats`): the four methods reach the daemon for the
/// plugin's own accounts with the scope each needs, `chat.instance` named by id; another
/// account's, or a call without the scope, goes no further.
#[tokio::test(start_paused = true)]
async fn conversations_are_opened_and_reached_in_the_plugins_own_accounts_only() {
    let session = "33333333-2222-4333-8444-555555555555";
    let run = Run::start(grant(
        AttachKind::Account,
        &["chat.send", "chat.read"],
        &[alice()],
    ))
    .await;
    let start =
        json!({ "instance": "alice", "folder": "/work/app", "key": "k1", "mode": "default" });
    run.plugin.call("chats.start", start).await.unwrap();
    for (api, params) in [
        (
            "chats.command",
            json!({ "chat": { "instance": "alice", "session": session }, "key": "c1", "action": { "kind": "stop" } }),
        ),
        (
            "chats.items",
            json!({ "chat": { "instance": "alice", "session": session }, "cursor": "o0" }),
        ),
        (
            "chats.itemText",
            json!({ "chat": { "instance": "alice", "session": session }, "item": "i1" }),
        ),
    ] {
        run.plugin.call(api, params).await.unwrap();
        let (_, sent) = run.host.calls().last().cloned().unwrap();
        assert_eq!(
            sent["chat"]["instance"],
            json!(alice().to_string()),
            "{api}"
        );
    }
    for (api, params) in [
        (
            "chats.start",
            json!({ "instance": "bob", "folder": "/work/app", "key": "k2", "mode": "default" }),
        ),
        (
            "chats.command",
            json!({ "chat": { "instance": "bob", "session": session }, "key": "c2", "action": { "kind": "stop" } }),
        ),
        (
            "chats.items",
            json!({ "chat": { "instance": "bob", "session": session }, "cursor": "o0" }),
        ),
        (
            "chats.itemText",
            json!({ "chat": { "instance": "bob", "session": session }, "item": "i1" }),
        ),
    ] {
        let calls = run.host.calls().len();
        let (code, message) = refusal(run.plugin.call(api, params).await);
        assert_eq!(code, ErrorCode::Denied, "{api}");
        assert!(
            message.contains("not attached to that account"),
            "{api}: {message}"
        );
        assert_eq!(run.host.calls().len(), calls, "{api} reached the daemon");
    }

    let reader = Run::start(grant(AttachKind::Account, &["chat.read"], &[alice()])).await;
    let (code, message) = refusal(
        reader
            .plugin
            .call(
                "chats.start",
                json!({ "instance": "alice", "folder": "/w", "key": "k", "mode": "default" }),
            )
            .await,
    );
    assert_eq!(code, ErrorCode::Denied);
    assert!(message.contains("chat.send"), "{message}");
    let sender = Run::start(grant(AttachKind::Account, &["chat.send"], &[alice()])).await;
    let (code, message) = refusal(
        sender
            .plugin
            .call(
                "chats.items",
                json!({ "chat": { "instance": "alice", "session": session }, "cursor": "o0" }),
            )
            .await,
    );
    assert_eq!(code, ErrorCode::Denied);
    assert!(message.contains("chat.read"), "{message}");
}
