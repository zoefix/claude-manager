use std::collections::BTreeSet;

use cm_model::InstanceId;
use pretty_assertions::assert_eq;
use serde_json::json;

use super::*;
use crate::event::Removed;
use crate::method::{METHODS, STREAM_METHODS};
use crate::remote::PairingView;

/// Everything a plugin may reach, one item a line: whatever opens or closes shows in its diff.
const REACHABLE: &str = include_str!("../tests/fixtures/plugin_api.txt");

/// What no plugin may ever call (`docs/plugins.md`), one by one.
const NEVER_METHODS: &[&str] = &[
    // Signing Claude in and out.
    "engine.authorize",
    "engine.submitCode",
    "engine.openPage",
    "engine.cancel",
    "engine.signOut",
    "engine.declineOffer",
    "login.dismiss",
    // Codex: signing it in and out, and which of Claude and Codex an account has.
    "instance.addProvider",
    "instance.removeProvider",
    "codex.signIn",
    "codex.openSignInPage",
    "codex.cancelSignIn",
    "codex.signOut",
    "codex.refresh",
    "codex.models",
    // What every conversation of an account is told to follow.
    "instructions.set",
    "codex.instructions",
    "codex.saveInstructions",
    // The Claude Manager membership.
    "auth.status",
    "auth.signInOptions",
    "auth.sendCode",
    "auth.register",
    "auth.login",
    "auth.logout",
    "auth.startWebSignIn",
    "auth.cancelWebSignIn",
    "auth.passkeys",
    "auth.removePasskey",
    "auth.addPasskey",
    "auth.identities",
    "profile.update",
    "profile.setAvatar",
    "profile.removeAvatar",
    // Updates.
    "update.status",
    "update.check",
    "update.download",
    "update.file",
    "update.withoutPatch",
    // This computer's data as a whole.
    "system.reset",
    "system.shutdown",
    "backup.create",
    "backup.inspect",
    "backup.restore",
    "account.archive.create",
    "account.archive.inspect",
    "account.archive.import",
    "account.archive.cancel",
    // Where accounts' Linux disks are, by paths on this computer.
    "diskLocation.list",
    "diskLocation.check",
    "diskLocation.recheck",
    "diskLocation.setDefault",
    "diskLocation.relocate",
    "instance.moveDisk",
    "instance.moveDisk.cancel",
    "instance.moveDisk.back",
    "instance.moveDisk.removeOld",
    "instance.moveDisk.keepOld",
    "feedback.prepare",
    "feedback.addImage",
    "feedback.removeImage",
    "feedback.submit",
    "feedback.discard",
    "feedback.claudeList",
    "feedback.claudeGet",
    // Direct control: every stream, and letting this computer's `ssh` in.
    "terminal.attach",
    "chatHost.attach",
    "logs.tail",
    "ssh.connect",
    "desktop.open",
    "sshServer.terminal",
    "team.taskTools",
    "chat.watch",
    "ssh.enable",
    // The person's own SSH: the hosts, user names and key files of `~/.ssh/config`, the keys
    // there, and signing in to their server with a password.
    "sshServer.scanConfig",
    "sshServer.import",
    "sshServer.installKey",
    // Running programs on this computer.
    "team.addAgent",
    "team.updateAgent",
    "guard.restore",
    // Phone remote control.
    "remote.status",
    "remote.setEnabled",
    "remote.reconnect",
    "remote.pairBegin",
    "remote.pairCancel",
    "remote.pairAnswer",
    "remote.phoneSet",
    "remote.phoneRemove",
    "remote.activity",
    "remote.noticeDismiss",
    "remote.phoneSignOut",
    "remote.phoneTerminalEnd",
    // The app's own notice window: what waits for the person, and until when it is quiet.
    "deskNotice.list",
    "deskNotice.dismiss",
    "deskNotice.setQuiet",
    "deskNotice.setSight",
    // Voice input: its keys, the microphone's sound and what the person says.
    "voice.start",
    "voice.audio",
    "voice.finish",
    "voice.cancel",
    "voice.polish",
    "voice.test",
    "voice.status",
    "voice.setKey",
    "voice.models",
    // Plugins hear events through their host, filtered by scope.
    "events.subscribe",
];

/// Whatever is added under these later stays out of plugins' reach too.
const NEVER_PREFIXES: &[&str] = &[
    "auth.",
    "profile.",
    "update.",
    "backup.",
    "account.archive.",
    "diskLocation.",
    "instance.moveDisk",
    "feedback.",
    "remote.",
    "deskNotice.",
    "plugin.",
    "store.",
    "voice.",
    "codex.",
];

const NEVER_EVENTS: &[&str] = &[
    "login.requested",
    "engine.authorization",
    "engine.offer",
    "auth.changed",
    "remote.pairing",
    "instance.moveDisk.progress",
    "instance.moveDisk.ended",
    "diskLocation.changed",
    "deskNotice.changed",
    "voice.partial",
    "voice.polishing",
];

/// What may answer with a secret: kept from plugins until a version without it exists.
const SECRET_METHODS: &[&str] = &[
    // Sign-in links and codes waiting for the person.
    "system.snapshot",
    // An MCP server's arguments or address may carry a key.
    "mcp.list",
    "mcp.setEnabled",
    // An agent's fixed arguments may carry a key.
    "team.agents",
    "team.checkAgent",
];

const SECRET_EVENTS: &[&str] = &["snapshot", "team.agents"];

/// What could send a saved password to an address its caller names: the secret stays while the
/// address changes.
const SENDS_SECRETS_METHODS: &[&str] = &["proxy.update", "sshServer.update", "sshServer.test"];

/// What would let a plugin run programs on this computer itself, without going through Claude.
const RUNS_HERE_METHODS: &[&str] = &[
    // Runs the program its caller names.
    "team.agentOptions",
    // Sets commands that run on this computer for the project, and those members run unasked.
    "crew.updateProject",
    // Puts the folder its caller names first on the shell's `PATH`.
    "shortcuts.install",
    // Approves a command that only a person who sees it whole may approve (`docs/crew.md`).
    "crew.approve",
];

/// What only the app itself asks for.
const APP_ONLY_METHODS: &[&str] = &[
    // Names a file by its path on this computer.
    "browser.openFile",
    "chat.addFile",
    "chat.desktop",
    "chat.desktopCommand",
    "chat.ask",
    "chat.sendState",
    "chat.subSessionModels",
    "chat.switchSubSessions",
    "chat.runningTasks",
    "chat.promptHistory",
    "proxy.recheck",
];

const APP_ONLY_EVENTS: &[&str] = &["chat.tasks"];

/// Closed for now; each opens only together with checks made for plugins.
const NOT_YET_METHODS: &[&str] = &[
    "mcp.add",
    "proxy.create",
    "proxy.testDraft",
    "shortcuts.status",
    "crew.createProject",
    "crew.addMember",
    "crew.updateMember",
    "crew.applyLineup",
    "crew.startGoal",
    "crew.sendGoal",
    "crew.answerAsk",
    "crew.mergeTasks",
    "crew.landGoal",
    "crew.dismissLanding",
    "crew.transcript",
    "crew.jobs",
    "crew.stopJob",
    "crew.machines",
    "crew.handover",
    "crew.endRest",
    "crew.cleanOldWorktrees",
    "crew.board",
    "crew.thread",
    "crew.boardPost",
    "crew.boardSettle",
    "crew.boardWake",
    "team.removeAgent",
];

const NOT_YET_EVENTS: &[&str] = &["crew.taskEvents", "crew.job", "crew.board"];

/// Names the plugin host keeps for itself, and those of managing plugins.
const HOST_PREFIXES: &[&str] = &[
    "clock.",
    "events.",
    "http.",
    "storage.",
    "ui.",
    "log.",
    "notify.",
    "lifecycle.",
    "tools.",
    "official.",
    "plugin.",
    "store.",
];

fn plugin_entries() -> impl Iterator<Item = (&'static Exposed, Scope, Access, &'static str)> {
    exposed().iter().filter_map(|entry| match entry.exposure {
        Exposure::Plugin { scope, access, api } => Some((entry, scope, access, api)),
        Exposure::Never => None,
    })
}

/// The name of a scope or an access on the wire.
fn wire_name(value: impl Serialize) -> String {
    serde_json::from_value(serde_json::to_value(value).unwrap()).unwrap()
}

fn assert_closed(methods: &[&str], events: &[&str]) {
    for name in methods {
        let entry = by_method(name).unwrap_or_else(|| panic!("{name} is not in the table"));
        assert_eq!(entry.exposure, Exposure::Never, "{name}");
    }
    for name in events {
        let entry = exposed_events()
            .iter()
            .find(|entry| entry.event == *name)
            .unwrap_or_else(|| panic!("{name} is not an event"));
        assert_eq!(entry.exposure, EventExposure::Never, "{name}");
    }
}

fn is_noun_dot_verb(name: &str) -> bool {
    let Some((noun, verb)) = name.rsplit_once('.') else {
        return false;
    };
    noun.split('.').all(|part| {
        part.starts_with(|c: char| c.is_ascii_lowercase())
            && part.bytes().all(|b| b.is_ascii_alphabetic())
    }) && !verb.is_empty()
        && verb.bytes().all(|b| b.is_ascii_alphabetic())
}

#[test]
fn every_method_of_the_table_is_classified_in_its_order() {
    let names: Vec<&str> = exposed().iter().map(|entry| entry.method).collect();
    let table: Vec<&str> = METHODS.iter().chain(STREAM_METHODS).copied().collect();
    assert_eq!(names, table);
    assert_eq!(exposed().len(), METHODS.len() + STREAM_METHODS.len());
    for entry in exposed() {
        assert_eq!(
            entry.stream,
            STREAM_METHODS.contains(&entry.method),
            "{}",
            entry.method
        );
        assert_eq!(by_method(entry.method), Some(entry));
    }
    assert_eq!(by_method("instance.explode"), None);
}

#[test]
fn the_table_keeps_each_methods_types_and_docs() {
    let list = by_method("instance.list").unwrap();
    assert_eq!((list.params, list.output), ("()", "Vec<InstanceView>"));
    assert_eq!(list.docs, " Every account, in the person's order.\n");
    let start = by_method("chat.start").unwrap();
    assert_eq!(start.params, "chat::StartChat");
    let quota = by_method("instance.quota").unwrap();
    assert_eq!(
        (quota.params, quota.output),
        ("InstanceTarget", "InstanceQuota")
    );
    assert_eq!(quota.docs.lines().count(), 2);
    assert!(quota.docs.ends_with(" Never starts the account.\n"));
    assert_eq!(by_api("accounts.quota"), Some(quota));
    assert_eq!(quota.exposure.scope(), Some(Scope::AccountsRead));
}

#[test]
fn plugins_reach_exactly_what_the_list_names() {
    let methods = plugin_entries().map(|(entry, scope, access, api)| {
        let (scope, access) = (wire_name(scope), wire_name(access));
        format!("{scope}: {access} {api} ({})", entry.method)
    });
    let events = exposed_events().iter().filter_map(|entry| {
        let EventExposure::Plugin { scope, api } = entry.exposure else {
            return None;
        };
        Some(format!(
            "{}: event {api} ({})",
            wire_name(scope),
            entry.event
        ))
    });
    let open: BTreeSet<String> = methods.chain(events).collect();
    let listed: Vec<&str> = REACHABLE
        .lines()
        .filter(|line| !line.starts_with('#'))
        .collect();
    let unlisted: Vec<_> = open
        .iter()
        .filter(|line| !listed.contains(&line.as_str()))
        .collect();
    let closed: Vec<_> = listed
        .iter()
        .filter(|line| !open.contains(**line))
        .collect();
    assert!(
        unlisted.is_empty() && closed.is_empty(),
        "tests/fixtures/plugin_api.txt is out of step with the tables: add {unlisted:#?} and \
         drop {closed:#?}"
    );
    assert!(listed.is_sorted_by(|a, b| a < b), "sorted, each item once");
}

#[test]
fn what_no_plugin_may_call_is_never_exposed() {
    assert_closed(NEVER_METHODS, NEVER_EVENTS);
    for entry in exposed() {
        if entry.stream || NEVER_PREFIXES.iter().any(|p| entry.method.starts_with(p)) {
            assert_eq!(entry.exposure, Exposure::Never, "{}", entry.method);
        }
    }
}

#[test]
fn what_would_run_programs_on_this_computer_is_never_exposed() {
    assert_closed(RUNS_HERE_METHODS, &[]);
}

#[test]
fn what_could_send_a_saved_password_elsewhere_is_never_exposed() {
    assert_closed(SENDS_SECRETS_METHODS, &[]);
}

#[test]
fn what_may_carry_a_secret_or_is_the_apps_own_stays_closed() {
    assert_closed(SECRET_METHODS, SECRET_EVENTS);
    assert_closed(APP_ONLY_METHODS, APP_ONLY_EVENTS);
}

#[test]
fn what_is_not_open_yet_stays_closed() {
    assert_closed(NOT_YET_METHODS, NOT_YET_EVENTS);
}

#[test]
fn public_names_are_unique_and_follow_noun_dot_verb() {
    let mut seen = BTreeSet::new();
    for (entry, _, _, api) in plugin_entries() {
        assert!(is_noun_dot_verb(api), "{}: {api}", entry.method);
        assert!(seen.insert(api), "{api} is given twice");
        assert!(
            !HOST_PREFIXES.iter().any(|prefix| api.starts_with(prefix)),
            "{api} is the plugin host's"
        );
        assert_eq!(by_api(api), Some(entry));
    }
    assert_eq!(by_api("engine.authorize"), None);
    assert_eq!(by_api("accounts.explode"), None);
}

/// Events and methods have a space of public names each: `crew.inbox` is both the inbox and the
/// event that keeps it current.
#[test]
fn public_names_of_events_are_unique_and_follow_noun_dot_verb() {
    let mut seen = BTreeSet::new();
    for entry in exposed_events() {
        let Some(api) = entry.exposure.api() else {
            continue;
        };
        assert!(is_noun_dot_verb(api), "{}: {api}", entry.event);
        assert!(seen.insert(api), "{api} is given twice");
        assert!(
            !HOST_PREFIXES.iter().any(|prefix| api.starts_with(prefix)),
            "{api} is the plugin host's"
        );
        assert_eq!(event_by_api(api), Some(entry));
    }
    assert_eq!(event_by_api("instance.changed"), None);
    assert_eq!(event_by_api("snapshot"), None);
}

/// Docs name a method or an event by its name inside the daemon; where one name is both, both go
/// by the same public name.
#[test]
fn a_method_and_an_event_of_one_name_have_one_public_name() {
    for event in exposed_events() {
        let Some(method) = by_method(event.event) else {
            continue;
        };
        if let (Some(api), Some(heard)) = (method.exposure.api(), event.exposure.api()) {
            assert_eq!(api, heard, "{}", event.event);
        }
    }
}

#[test]
fn every_method_plugins_may_call_says_what_it_does() {
    for (entry, ..) in plugin_entries() {
        assert!(!entry.docs.trim().is_empty(), "{}", entry.method);
    }
}

#[test]
fn rate_groups_follow_access_and_scope() {
    let exposure = |scope, access| Exposure::Plugin {
        scope,
        access,
        api: "a.b",
    };
    let cases = [
        (Scope::ChatSend, Access::Write, RateGroup::ChatSend),
        (Scope::ChatSend, Access::Read, RateGroup::Read),
        (
            Scope::AccountsControl,
            Access::Write,
            RateGroup::AccountsControl,
        ),
        (Scope::CrewWrite, Access::Write, RateGroup::Write),
        (Scope::AccountsRead, Access::Read, RateGroup::Read),
    ];
    for (scope, access, group) in cases {
        assert_eq!(exposure(scope, access).rate_group(), Some(group));
    }
    assert_eq!(Exposure::Never.rate_group(), None);
    assert_eq!(
        serde_json::to_value([RateGroup::ChatSend, RateGroup::Read]).unwrap(),
        json!(["chat.send", "read"])
    );
}

#[test]
fn scopes_and_access_have_their_wire_names() {
    assert_eq!(
        serde_json::to_value([Scope::AccountsRead, Scope::SharePages, Scope::Mcp]).unwrap(),
        json!(["accounts.read", "sharePages", "mcp"])
    );
    assert_eq!(
        serde_json::from_value::<Scope>(json!("chat.send")).unwrap(),
        Scope::ChatSend
    );
    assert_eq!(serde_json::to_value(Access::Write).unwrap(), json!("write"));
}

#[test]
fn every_event_is_named_as_on_the_wire() {
    let names: BTreeSet<&str> = exposed_events().iter().map(|entry| entry.event).collect();
    assert_eq!(names.len(), exposed_events().len());
    for entry in exposed_events() {
        let decoded = serde_json::from_value::<Event>(json!({"event": entry.event, "data": 0}));
        let error = decoded.err().map(|error| error.to_string());
        assert!(
            !error.unwrap_or_default().contains("unknown variant"),
            "{}",
            entry.event
        );
    }
}

#[test]
fn an_events_name_is_the_one_it_is_sent_under() {
    let removed = Removed {
        id: InstanceId::generate(),
    };
    for event in [
        Event::InstanceRemoved(removed),
        Event::SharePagesChanged,
        Event::RemotePairing(Box::new(PairingView::Expired)),
    ] {
        let sent = serde_json::to_value(&event).unwrap();
        assert_eq!(sent["event"], event_name(&event));
    }
}

#[test]
fn events_are_heard_with_their_scope() {
    let removed = Event::InstanceRemoved(Removed {
        id: InstanceId::generate(),
    });
    assert_eq!(event_scope(&removed), Some(Scope::AccountsRead));
    assert_eq!(
        event_scope(&Event::SharePagesChanged),
        Some(Scope::SharePages)
    );
    assert_eq!(
        event_exposure(&removed),
        EventExposure::Plugin {
            scope: Scope::AccountsRead,
            api: "accounts.removed",
        }
    );
    let pairing = Event::RemotePairing(Box::new(PairingView::Expired));
    assert_eq!(event_scope(&pairing), None);
    assert_eq!(event_exposure(&pairing), EventExposure::Never);
    assert_eq!(event_scope(&Event::DaemonStopping), None);
}
