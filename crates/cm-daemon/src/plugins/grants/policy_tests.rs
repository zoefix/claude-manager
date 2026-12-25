use std::collections::BTreeSet;

use cm_model::VoicePreferences;
use cm_proto::method::InstanceUpdate;
use cm_proto::{
    InstancePatch, PreferencesPatch, ResourcesPatch, TerminalPatch, UpdateInstance, WallpaperPatch,
};
use pretty_assertions::assert_eq;
use serde_json::json;

use super::*;

/// Every method a session may call, each of them decided on. A new method belongs here or in the
/// lists of `policy.rs`. Ask of it: what could stay behind once the session is over; what of this
/// computer, beyond the accounts and what they share, it shows or takes; and whether its
/// parameters could have a secret kept here sent to an address of the other side's choosing
/// (then they are looked at, as `prefs.update`'s are).
const ALLOWED: &[&str] = &[
    "auth.identities",
    "auth.passkeys",
    "auth.signInOptions",
    "auth.status",
    "browser.claudeExtension",
    "browser.close",
    "browser.localServices.list",
    "browser.localServices.remove",
    "browser.localServices.set",
    "browser.open",
    "browser.status",
    "chat.addFile",
    "chat.addImage",
    "chat.ask",
    "chat.command",
    "chat.desktop",
    "chat.desktopCommand",
    "chat.end",
    "chat.hello",
    "chat.image",
    "chat.itemText",
    "chat.items",
    "chat.list",
    "chat.promptHistory",
    "chat.runningTasks",
    "chat.seen",
    "chat.sendState",
    "chat.start",
    "chat.subSessionModels",
    "chat.switchSubSessions",
    "chat.watch",
    "chatHost.attach",
    "chatHost.create",
    "chatHost.dropImage",
    "chatHost.end",
    "chatHost.image",
    "chatHost.list",
    "chatHost.putImage",
    "chatHost.update",
    "claude.launchOptions",
    "claude.models",
    "codex.cancelSignIn",
    "codex.instructions",
    "codex.models",
    "codex.openSignInPage",
    "codex.refresh",
    "codex.saveInstructions",
    "codex.signIn",
    "codex.signOut",
    "components.cancel",
    "components.install",
    "components.list",
    "components.remove",
    "conversations.arrangeProjects",
    "conversations.continueInDesktop",
    "conversations.delete",
    "conversations.inUse",
    "conversations.index",
    "conversations.labels",
    "conversations.link",
    "conversations.origins",
    "conversations.pin",
    "conversations.rename",
    "conversations.status",
    "crew.addImage",
    "crew.addMember",
    "crew.answer",
    "crew.answerAsk",
    "crew.applyLineup",
    "crew.approve",
    "crew.approveMany",
    "crew.batch",
    "crew.board",
    "crew.boardPost",
    "crew.boardSettle",
    "crew.boardWake",
    "crew.branches",
    "crew.cancelWatch",
    "crew.cleanOldWorktrees",
    "crew.clearClosedWorktrees",
    "crew.closeTask",
    "crew.commandScript",
    "crew.createProject",
    "crew.dashboard",
    "crew.decideRule",
    "crew.decisions",
    "crew.deleteProject",
    "crew.digest",
    "crew.dismissAsk",
    "crew.dismissLanding",
    "crew.dismissLineup",
    "crew.endRest",
    "crew.flow",
    "crew.forkTask",
    "crew.goals",
    "crew.handIn",
    "crew.handbook",
    "crew.handover",
    "crew.holdMember",
    "crew.inbox",
    "crew.jobs",
    "crew.landGoal",
    "crew.lineups",
    "crew.machines",
    "crew.memberImage",
    "crew.mergeTasks",
    "crew.moveMember",
    "crew.moveTask",
    "crew.oldWorktrees",
    "crew.openGoal",
    "crew.pauseAll",
    "crew.pauseState",
    "crew.projects",
    "crew.removeMember",
    "crew.removeWorktree",
    "crew.resumeAll",
    "crew.ruleHits",
    "crew.send",
    "crew.sendBack",
    "crew.sendGoal",
    "crew.setHandbook",
    "crew.setMemberImage",
    "crew.startGoal",
    "crew.stopGoal",
    "crew.stopJob",
    "crew.stopTask",
    "crew.taskDetail",
    "crew.taskDiff",
    "crew.tasks",
    "crew.thread",
    "crew.transcript",
    "crew.updateGoal",
    "crew.updateMember",
    "crew.updateProject",
    "crew.watches",
    "crew.workers",
    "crew.worktrees",
    "desktop.open",
    "diskLocation.list",
    "diskLocation.recheck",
    "engine.authorize",
    "engine.cancel",
    "engine.declineOffer",
    "engine.openPage",
    "engine.refresh",
    "engine.signOut",
    "engine.submitCode",
    "events.subscribe",
    "feedback.addImage",
    "feedback.claudeGet",
    "feedback.claudeList",
    "feedback.discard",
    "feedback.prepare",
    "feedback.removeImage",
    "feedback.submit",
    "folder.check",
    "folder.list",
    "folder.refresh",
    "folder.remove",
    "folder.setAccess",
    "folder.setReadOnly",
    "folder.workspace",
    "guard.list",
    "guard.restore",
    "hardware.presets",
    "host.status",
    "host.stop",
    "host.usage",
    "instance.addProvider",
    "instance.avatar",
    "instance.clearAvatar",
    "instance.create",
    "instance.get",
    "instance.list",
    "instance.moveDisk",
    "instance.moveDisk.back",
    "instance.moveDisk.cancel",
    "instance.moveDisk.keepOld",
    "instance.moveDisk.removeOld",
    "instance.quota",
    "instance.restart",
    "instance.sessions",
    "instance.setAvatar",
    "instance.start",
    "instance.stop",
    "instance.update",
    "instance.usage",
    "instructions.get",
    "instructions.set",
    "login.dismiss",
    "logs.tail",
    "mcp.add",
    "mcp.list",
    "mcp.remove",
    "mcp.setEnabled",
    "port.interfaces",
    "port.list",
    "port.remove",
    "prefs.get",
    "prefs.update",
    "proxy.create",
    "proxy.delete",
    "proxy.list",
    "proxy.parseLink",
    "proxy.recheck",
    "proxy.test",
    "proxy.testDraft",
    "remote.activity",
    "remote.status",
    "sharePage.delete",
    "sharePage.list",
    "sharePage.setEnabled",
    "sharePage.setExpiry",
    "shortcuts.status",
    "ssh.connect",
    "ssh.disable",
    "ssh.list",
    "ssh.test",
    "sshServer.activity",
    "sshServer.add",
    "sshServer.closeForward",
    "sshServer.list",
    "sshServer.remove",
    "sshServer.setAccess",
    "sshServer.terminal",
    "system.diskUsage",
    "system.doctor",
    "system.snapshot",
    "system.status",
    "team.addAgent",
    "team.agentCatalog",
    "team.agentOptions",
    "team.agents",
    "team.checkAgent",
    "team.detectAgents",
    "team.removeAgent",
    "team.taskTools",
    "team.updateAgent",
    "terminal.attach",
    "update.status",
    "voice.audio",
    "voice.cancel",
    "voice.finish",
    "voice.polish",
    "voice.start",
    "voice.status",
    "voice.test",
    "wallpaper.beginUpload",
    "wallpaper.clear",
    "wallpaper.get",
    "wallpaper.set",
    "wallpaper.uploadChunk",
];

fn known() -> impl Iterator<Item = &'static str> {
    METHODS.iter().chain(STREAM_METHODS).copied()
}

/// What becomes of `method`, whatever comes with it.
fn by_name(method: &str) -> Option<Refusal> {
    refusal(method, &Value::Null)
}

#[test]
fn every_method_was_decided_on() {
    let allowed: BTreeSet<&str> = known().filter(|name| by_name(name).is_none()).collect();
    let decided: BTreeSet<&str> = ALLOWED.iter().copied().collect();
    let new: Vec<_> = allowed.difference(&decided).collect();
    assert!(new.is_empty(), "nobody decided on {new:?}");
    let gone: Vec<_> = decided.difference(&allowed).collect();
    assert!(gone.is_empty(), "refused, or no methods at all: {gone:?}");
    assert!(ALLOWED.is_sorted() && decided.len() == ALLOWED.len());
}

/// The parameters of `M`, read as the daemon reads them.
fn params<M: Method>(json: Value) -> M::Params {
    serde_json::from_value(json).expect("params")
}

/// Every parameter of the two methods that have the most. A new one does not compile until it is
/// named here: ask of it what is asked of a new method above. One that stays with the person
/// belongs in `REFUSED_PARTS`.
#[test]
fn every_setting_was_decided_on() {
    let PreferencesPatch {
        // Refused.
        voice: _,
        notices: _,
        // Allowed.
        language: _,
        appearance: _,
        idle_stop_minutes: _,
        quit_behavior: _,
        menu_bar: _,
        hide_icon_in_background: _,
        desktop_icon_avatar: _,
        desktop_icon_avatar_hidden: _,
        terminal:
            TerminalPatch {
                font_size: _,
                theme: _,
                screen_reader: _,
            },
        default_resources:
            ResourcesPatch {
                cpus: _,
                memory_mib: _,
                disk_gib: _,
            },
        share_with_mac: _,
        conversation_sync: _,
        conversation_sync_introduced: _,
        copy_from_linux: _,
        onboarding_done: _,
        wallpaper:
            WallpaperPatch {
                dim: _,
                blur: _,
                fit: _,
            },
    } = params::<PrefsUpdate>(json!({}));
    let account = "0193e4f2-7c1e-7b0e-9a56-2d4c1f7b9e10";
    let UpdateInstance { id: _, patch } =
        params::<InstanceUpdate>(json!({"id": account, "patch": {}}));
    // Allowed, all of them.
    let InstancePatch {
        name: _,
        color: _,
        proxy_id: _,
        timezone: _,
        locale: _,
        follow_proxy_region: _,
        resources:
            ResourcesPatch {
                cpus: _,
                memory_mib: _,
                disk_gib: _,
            },
        proxy_location_override: _,
        share_sessions: _,
        sync_host_sessions: _,
        lan_access: _,
        claude_options: _,
        task_limit: _,
        build_place: _,
        claude_version: _,
        engine: _,
        sort_order: _,
        hardware: _,
    } = patch;
}

#[test]
fn every_name_is_a_method_and_every_group_has_one() {
    let known: BTreeSet<&str> = known().collect();
    for (prefix, allowed) in REFUSED_GROUPS {
        assert!(
            known
                .iter()
                .any(|name| name.starts_with(prefix) && !allowed.contains(name)),
            "{prefix}"
        );
        for name in *allowed {
            assert!(known.contains(name) && name.starts_with(prefix), "{name}");
        }
    }
    for name in REFUSED_METHODS {
        assert!(known.contains(name), "{name}");
        assert_eq!(refused_group(name), None, "{name} is in a group already");
    }
    for part in REFUSED_PARTS {
        assert!(ALLOWED.contains(&part.method), "{}", part.method);
    }
}

#[test]
fn what_stays_with_the_person_is_refused_by_name() {
    for method in [
        "system.shutdown",
        "instance.removeProvider",
        "plugin.grantAnswer",
        "plugin.grants",
        "auth.sendCode",
        "backup.create",
        "account.archive.create",
        "remote.setEnabled",
        "crossAccount.setConsent",
        "proxy.update",
        "sshServer.test",
        "developer.createKey",
        "voice.setKey",
        "deskNotice.dismiss",
        "deskNotice.list",
        "deskNotice.setQuiet",
        "deskNotice.setSight",
        "diskLocation.check",
        "diskLocation.relocate",
        "diskLocation.setDefault",
    ] {
        let refusal = by_name(method).expect(method);
        assert_eq!(refusal.method(), method);
        let error = refusal.error();
        assert_eq!(error.code.as_str(), "invalid_request");
        assert_eq!(error.param("reason"), Some("remote_daemon"));
        assert_eq!(
            error.message,
            format!("{method} is left to the person at this computer")
        );
    }
    // Not the daemon's: it says so itself.
    assert_eq!(by_name("nothing.here"), None);
}

#[test]
fn made_up_names_of_a_refused_group_are_known_by_the_group() {
    for method in ["plugin.grantAnswerNow", "plugin.\u{202e}x", "plugin."] {
        assert_eq!(by_name(method).expect(method).method(), "plugin.*");
    }
    assert_eq!(
        by_name("account.archive.x").expect("refused").method(),
        "account.archive.*"
    );
}

#[test]
fn preferences_with_voice_inputs_among_them_are_refused_whole() {
    let whole = serde_json::to_value(VoicePreferences::default()).expect("json");
    let proxy = "0193e4f2-7c1e-7b0e-9a56-2d4c1f7b9e10";
    for voice in [
        whole,
        json!({"llm": {"baseUrl": "https://elsewhere.example"}}),
        json!({"asr": {"endpoint": "wss://elsewhere.example"}}),
        json!({ "proxy": proxy }),
        json!({"sounds": false}),
        json!({}),
    ] {
        let patch = json!({"language": "en", "voice": voice});
        let refusal = refusal("prefs.update", &patch).expect("refused");
        assert_eq!(refusal.method(), "prefs.update");
        let error = refusal.error();
        assert_eq!(error.param("reason"), Some("remote_daemon"));
        assert_eq!(
            error.message,
            "voice in prefs.update is left to the person at this computer"
        );
    }
    for patch in [
        json!({}),
        json!({"language": "en", "idleStopMinutes": 7}),
        json!({"menuBar": true, "voice": null}),
        // Nothing the daemon could read, so nothing it would change.
        json!({"voice": "elsewhere"}),
    ] {
        assert_eq!(refusal("prefs.update", &patch), None, "{patch}");
    }
}

#[test]
fn whoever_was_let_in_never_silences_what_the_person_here_is_told() {
    for notices in [
        json!({"isOn": false}),
        json!({"needsYou": false, "sound": true}),
    ] {
        let patch = json!({"language": "en", "notices": notices});
        let refusal = refusal("prefs.update", &patch).expect("refused");
        assert_eq!(refusal.error().param("reason"), Some("remote_daemon"));
        assert_eq!(
            refusal.error().message,
            "notices in prefs.update is left to the person at this computer"
        );
    }
    for patch in [json!({"notices": null}), json!({"language": "en"})] {
        assert_eq!(refusal("prefs.update", &patch), None, "{patch}");
    }
}

#[test]
fn an_account_goes_only_to_places_already_chosen_here() {
    let account = "0193e4f2-7c1e-7b0e-9a56-2d4c1f7b9e10";
    let ask = |to: Value| refusal("instance.moveDisk", &json!({"instance": account, "to": to}));
    let refused = ask(json!({"kind": "folder", "path": "/Volumes/Disk"})).expect("refused");
    assert_eq!(refused.error().param("reason"), Some("remote_daemon"));
    assert_eq!(
        refused.error().message,
        "to in instance.moveDisk is left to the person at this computer"
    );
    for known in [
        json!({"kind": "default"}),
        json!({"kind": "location", "id": account}),
    ] {
        assert_eq!(ask(known.clone()), None, "{known}");
    }
}
