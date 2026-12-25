use cm_chat::conversation::{SessionWorktree, SwitchPart, SwitchReport, SwitchStanding};
use cm_chat::wire::Ready;
use cm_model::{InstanceId, Provider};
use cm_proto::chat::limits::{MAX_QUEUE, MAX_SEND_CHARS};
use cm_proto::chat::{ChatImage, ImageType, PermissionModeId};

use super::*;
use crate::chat::launch::claude_args;
use crate::chat::runner::config::{SavedImage, WorktreeBase, WorktreeLaunch};
use crate::mcp::codex::Conversations;

const SESSION: &str = "0f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";
const NEXT: &str = "1f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";

fn saved() -> SavedConversation {
    let mut config = RunnerConfig::new(
        LaunchStart::New {
            session: SESSION.into(),
        },
        LaunchChoice {
            mode: Some(PermissionModeId::Plan),
            effort: Some("xhigh".into()),
            ..LaunchChoice::default()
        },
    );
    config.queue = vec![SavedMessage {
        key: "k1".into(),
        text: "第一則\n很長".into(),
        images: vec![SavedImage {
            image: ChatImage {
                id: "img-1".into(),
                media_type: ImageType::Png,
                bytes: 3,
                thumbnail: None,
            },
            stored: "a".repeat(32),
        }],
        is_held: false,
        is_handed: false,
    }];
    SavedConversation::new(&config)
}

#[test]
fn is_replaced_whole_and_read_back_as_it_was() {
    let dir = tempfile::TempDir::new().unwrap();
    let mut kept = saved();
    save(dir.path(), &kept).unwrap();
    kept.chats.push(NEXT.into());
    kept.is_unseen = true;
    kept.limit = Some(DesktopUsageLimit {
        window: Some("five_hour".into()),
        resets_at: Some(kept.updated_at),
    });
    save(dir.path(), &kept).unwrap();
    assert_eq!(load(dir.path()), Some(kept.clone()));
    let config = kept.resume_config().unwrap();
    assert_eq!((config.queue, config.limit), (kept.queue, kept.limit));
    let names: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(names, [FILE], "no staged file is left");
}

#[test]
fn a_message_held_for_the_person_stays_so_and_any_other_reads_as_it_always_did() {
    let dir = tempfile::TempDir::new().unwrap();
    let file = dir.path().join(FILE);
    let mut kept = saved();
    save(dir.path(), &kept).unwrap();
    // What an older version wrote, and what it reads of a message that goes by itself.
    assert!(!std::fs::read_to_string(&file).unwrap().contains("isHeld"));
    assert!(!load(dir.path()).unwrap().queue[0].is_held);

    kept.queue[0].is_held = true;
    save(dir.path(), &kept).unwrap();
    let config = load(dir.path()).unwrap().resume_config().unwrap();
    assert!(config.queue[0].is_held);
    assert!(SavedConversation::new(&config).queue[0].is_held);
}

/// What Codex's server runs of it goes on showing the token it was started with.
#[test]
fn a_conversation_with_codex_keeps_its_token_and_claude_writes_none() {
    let dir = tempfile::TempDir::new().unwrap();
    let file = dir.path().join(FILE);
    let mut kept = saved();
    save(dir.path(), &kept).unwrap();
    assert!(!std::fs::read_to_string(&file).unwrap().contains("mcpToken"));
    let config = load(dir.path()).unwrap().resume_config().unwrap();
    assert_eq!(config.mcp_token, None);

    let token = Conversations::default().token(InstanceId::generate(), SESSION, None);
    kept.mcp_token = Some(token.clone());
    save(dir.path(), &kept).unwrap();
    let config = load(dir.path()).unwrap().resume_config().unwrap();
    assert_eq!(config.mcp_token.as_ref(), Some(&token));
    assert_eq!(SavedConversation::new(&config).mcp_token, Some(token));
}

#[test]
fn what_codex_was_given_and_the_turn_it_ran_are_kept_and_claude_writes_neither() {
    let dir = tempfile::TempDir::new().unwrap();
    let file = dir.path().join(FILE);
    let mut kept = saved();
    save(dir.path(), &kept).unwrap();
    let written = std::fs::read_to_string(&file).unwrap();
    assert!(!written.contains("isHanded") && !written.contains("runningTurn"));
    let config = load(dir.path()).unwrap().resume_config().unwrap();
    assert!(!config.queue[0].is_handed && config.running_turn.is_none());

    kept.queue[0].is_handed = true;
    kept.running_turn = Some(NEXT.into());
    save(dir.path(), &kept).unwrap();
    let config = load(dir.path()).unwrap().resume_config().unwrap();
    assert!(config.queue[0].is_handed);
    assert_eq!(config.running_turn.as_deref(), Some(NEXT));
    // Until the engine has them back, the next one keeps them as they were.
    let again = SavedConversation::new(&config);
    assert_eq!(
        (again.queue, again.running_turn),
        (kept.queue, kept.running_turn)
    );
}

#[test]
fn a_switch_that_waits_is_kept_and_one_in_words_unknown_here_let_go_alone() {
    let dir = tempfile::TempDir::new().unwrap();
    let file = dir.path().join(FILE);
    let mut kept = saved();
    save(dir.path(), &kept).unwrap();
    assert!(!std::fs::read_to_string(&file).unwrap().contains("switch"));
    let part = |value: &str, standing| {
        Some(SwitchPart {
            value: value.into(),
            standing,
        })
    };
    let refused = SwitchStanding::Refused {
        reason: Some("no such model".into()),
    };
    for (model, effort) in [
        (SwitchStanding::Done, SwitchStanding::Waiting),
        (refused, SwitchStanding::LeftOut),
    ] {
        kept.switch = Some(SwitchReport {
            model: part("opus", model),
            effort: part("xhigh", effort),
        });
        save(dir.path(), &kept).unwrap();
        let config = load(dir.path()).unwrap().resume_config().unwrap();
        assert_eq!(config.switch, kept.switch);
        assert_eq!(SavedConversation::new(&config).switch, kept.switch);
    }

    let mut written = serde_json::to_value(&kept).unwrap();
    written["switch"]["model"]["standing"] = serde_json::json!({ "kind": "later" });
    std::fs::write(&file, written.to_string()).unwrap();
    let read = load(dir.path()).unwrap();
    assert_eq!((read.switch, read.queue), (None, kept.queue));
}

#[test]
fn a_message_taken_back_is_kept_by_its_key_and_an_older_file_has_none() {
    let dir = tempfile::TempDir::new().unwrap();
    let file = dir.path().join(FILE);
    let mut kept = saved();
    save(dir.path(), &kept).unwrap();
    // What an older version wrote.
    let written = std::fs::read_to_string(&file).unwrap();
    assert!(!written.contains("withdrawn"), "{written}");
    assert!(load(dir.path()).unwrap().withdrawn.is_empty());

    kept.withdrawn = vec![WithdrawnKey {
        key: "k0".into(),
        at: kept.updated_at,
    }];
    save(dir.path(), &kept).unwrap();
    let config = load(dir.path()).unwrap().resume_config().unwrap();
    assert_eq!(config.withdrawn, kept.withdrawn);
    // Until the engine has it back.
    assert_eq!(SavedConversation::new(&config).withdrawn, kept.withdrawn);
}

#[test]
fn a_turn_that_did_not_finish_is_kept_for_the_session_taken_up_again_alone() {
    let dir = tempfile::TempDir::new().unwrap();
    let mut kept = saved();
    save(dir.path(), &kept).unwrap();
    // What an older version wrote.
    let written = std::fs::read_to_string(dir.path().join(FILE)).unwrap();
    assert!(!written.contains("isTurnUnfinished"), "{written}");
    assert!(!load(dir.path()).unwrap().is_turn_unfinished);

    kept.is_turn_unfinished = true;
    kept.resume = Some(SESSION.into());
    save(dir.path(), &kept).unwrap();
    let config = load(dir.path()).unwrap().resume_config().unwrap();
    assert!(config.is_turn_unfinished);
    // Until the engine has it back.
    assert!(SavedConversation::new(&config).is_turn_unfinished);

    kept.resume = None;
    let fork = LaunchStart::Fork {
        session: SESSION.into(),
    };
    for start in [kept.start.clone(), fork] {
        kept.start = start;
        let config = kept.resume_config().unwrap();
        assert!(!config.is_turn_unfinished, "{:?}", config.start);
    }
}

#[test]
fn reads_back_more_of_the_longest_messages_than_a_queue_takes() {
    let dir = tempfile::TempDir::new().unwrap();
    let mut kept = saved();
    let longest = "😀".repeat(MAX_SEND_CHARS);
    kept.queue = (0..2 * MAX_QUEUE + 5)
        .map(|index| SavedMessage {
            key: format!("k{index}"),
            text: longest.clone(),
            images: Vec::new(),
            is_held: false,
            is_handed: false,
        })
        .collect();
    save(dir.path(), &kept).unwrap();
    let read = load(dir.path()).expect("the conversation is not lost");
    assert!(read.queue == kept.queue, "nor any message");
}

/// As a newer version may write it: none of its additions stand in an older one's way.
#[test]
fn passes_over_what_it_does_not_know() {
    let dir = tempfile::TempDir::new().unwrap();
    let mut written = serde_json::to_value(saved()).unwrap();
    written["later"] = serde_json::json!([{ "key": "k9" }]);
    written["queue"][0]["later"] = true.into();
    std::fs::write(dir.path().join(FILE), written.to_string()).unwrap();
    assert_eq!(load(dir.path()).unwrap().queue, saved().queue);
}

#[test]
fn never_makes_the_folder_of_a_host_that_went() {
    let dir = tempfile::TempDir::new().unwrap();
    let gone = dir.path().join("gone");
    assert!(save(&gone, &saved()).is_err());
    assert!(!gone.exists());
    assert_eq!(load(&gone), None);
}

#[test]
fn refuses_what_is_not_a_conversation_it_wrote() {
    let dir = tempfile::TempDir::new().unwrap();
    for broken in [&b"{"[..], b"[]", br#"{"format": 2}"#] {
        std::fs::write(dir.path().join(FILE), broken).unwrap();
        assert_eq!(load(dir.path()), None);
    }
    let mut odd = saved();
    odd.chats = vec!["../x".into()];
    save(dir.path(), &odd).unwrap();
    assert_eq!(load(dir.path()), None);
    let mut odd = saved();
    odd.resume = Some("--dangerously-skip-permissions".into());
    save(dir.path(), &odd).unwrap();
    assert_eq!(
        load(dir.path()),
        None,
        "nothing but session ids reaches a command line"
    );
}

#[test]
fn goes_on_with_the_last_conversation_and_its_queue() {
    let mut kept = saved();
    kept.chats.push(NEXT.into());
    kept.resume = Some(NEXT.into());
    kept.launch.worktree = Some(Default::default());
    let config = kept.resume_config().unwrap();
    assert_eq!(
        config.start,
        LaunchStart::Resume {
            session: NEXT.into()
        }
    );
    assert_eq!(config.chain, [SESSION.to_owned()]);
    assert_eq!(config.launch.mode, Some(PermissionModeId::Plan));
    assert_eq!(config.launch.worktree, None);
    assert_eq!(config.queue, kept.queue);
}

#[test]
fn starts_as_it_first_did_until_something_was_said() {
    let mut kept = saved();
    kept.launch.worktree = Some(Default::default());
    let config = kept.resume_config().unwrap();
    assert_eq!(
        config.start, kept.start,
        "nothing to resume: the same id again"
    );
    assert_eq!(config.launch.worktree, kept.launch.worktree);

    // A fork never resumes the session it came from: only its own, once it has one.
    kept.start = LaunchStart::Fork {
        session: SESSION.into(),
    };
    assert_eq!(kept.resume_config().unwrap().start, kept.start);
    kept.resume = Some(NEXT.into());
    assert_eq!(
        kept.resume_config().unwrap().start,
        LaunchStart::Resume {
            session: NEXT.into()
        }
    );
}

fn from_head() -> WorktreeLaunch {
    WorktreeLaunch {
        base: WorktreeBase::Head,
        sets_base: true,
        ..WorktreeLaunch::default()
    }
}

/// A conversation that left its worktree's name to `claude`, which made one.
fn in_a_made_worktree(start: LaunchStart) -> RunnerConfig {
    let mut config = RunnerConfig::new(
        start,
        LaunchChoice {
            worktree: Some(from_head()),
            ..LaunchChoice::default()
        },
    );
    config.opens_again(SessionWorktree {
        path: "/Users/someone/app/.claude/worktrees/bold-cat".into(),
        name: "bold-cat".into(),
        branch: None,
    });
    config
}

#[test]
fn opens_the_worktree_claude_made_until_something_was_said() {
    let dir = tempfile::TempDir::new().unwrap();
    let config = in_a_made_worktree(LaunchStart::New {
        session: SESSION.into(),
    });
    save(dir.path(), &SavedConversation::new(&config)).unwrap();
    let mut kept = load(dir.path()).unwrap();
    let mut again = kept.resume_config().unwrap();
    assert_eq!(again.start, config.start);
    assert_eq!(
        again.launch.worktree,
        Some(WorktreeLaunch {
            name: Some("bold-cat".into()),
            is_existing: true,
            ..from_head()
        }),
        "from the base it was made from"
    );
    let ready = Ready {
        plugin_dir: None,
        plugin_dirs: Vec::new(),
        rendezvous: "/r.json".into(),
        cli: None,
        marketplace: None,
        claimed: false,
    };
    let args = claude_args(&ready, &again.start, &again.launch, None);
    assert!(
        args.ends_with(&["--worktree".to_owned(), "bold-cat".to_owned()]),
        "{args:?}"
    );
    assert!(again.made_worktree.is_some());
    assert_eq!(
        SavedConversation::new(&again).made_worktree,
        kept.made_worktree,
        "the start after that knows it too"
    );

    again.forget_made_worktree();
    assert_eq!(
        again.launch.worktree,
        Some(from_head()),
        "removed since: another, as first chosen"
    );
    assert_eq!(again.made_worktree, None);

    kept.resume = Some(SESSION.into());
    let resumed = kept.resume_config().unwrap();
    assert_eq!(
        resumed.launch.worktree, None,
        "it finds its worktree by itself"
    );
    assert_eq!(resumed.made_worktree, None);
}

#[test]
fn a_fork_makes_a_worktree_of_its_own_each_time() {
    let fork = in_a_made_worktree(LaunchStart::Fork {
        session: SESSION.into(),
    });
    assert_eq!(fork.launch.worktree, Some(from_head()));
    assert_eq!(fork.made_worktree, None);
}

#[test]
fn a_fork_keeps_neither_the_session_it_came_from_nor_a_stand_in() {
    let config = RunnerConfig::new(
        LaunchStart::Fork {
            session: SESSION.into(),
        },
        LaunchChoice::default(),
    );
    let kept = SavedConversation::new(&config);
    assert!(kept.chats.is_empty(), "its own id comes with its `hello`");
    let dir = tempfile::TempDir::new().unwrap();
    save(dir.path(), &kept).unwrap();
    assert_eq!(load(dir.path()), Some(kept.clone()));
    let again = kept.resume_config().unwrap();
    assert_eq!(
        again.start, kept.start,
        "nothing of its own yet: it forks again"
    );
    assert!(again.chain.is_empty());

    // Once named, its own session is the conversation now, and the one it came from never is.
    let mut named = kept;
    named.chats = vec![NEXT.into()];
    named.resume = Some(NEXT.into());
    let again = named.resume_config().unwrap();
    assert_eq!(
        again.start,
        LaunchStart::Resume {
            session: NEXT.into()
        }
    );
    assert!(again.chain.is_empty());

    let mut new = saved();
    new.chats.clear();
    save(dir.path(), &new).unwrap();
    assert_eq!(load(dir.path()), None, "only a fork may have no id yet");
}

/// A conversation with Claude says nothing of a provider, and one that says nothing is Claude's,
/// as before there was another.
#[test]
fn only_a_conversation_that_is_not_claudes_names_its_provider() {
    let dir = tempfile::TempDir::new().unwrap();
    let file = dir.path().join(FILE);
    // As an earlier version wrote it.
    let earlier = serde_json::json!({
        "format": 1,
        "chats": [SESSION],
        "start": { "kind": "new", "session": SESSION },
        "launch": { "mode": "plan", "effort": "xhigh" },
        "last": { "mode": "auto", "model": "opus" },
        "isSubSession": false,
        "queue": [],
        "isUnseen": false,
        "title": "Fix auth",
        "updatedAt": "2026-12-01T08:00:00Z",
    });
    std::fs::write(&file, earlier.to_string()).unwrap();
    let mut kept = load(dir.path()).unwrap();
    let again = kept.resume_config().unwrap();
    for launch in [&kept.launch, &kept.last_known(), &again.launch] {
        assert_eq!(launch.provider, Provider::Claude);
    }
    let written = |kept: &SavedConversation| -> serde_json::Value {
        save(dir.path(), kept).unwrap();
        serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap()
    };
    assert_eq!(written(&kept), earlier);

    kept.launch.provider = Provider::Codex;
    let mut codexs = earlier;
    codexs["launch"]["provider"] = "codex".into();
    assert_eq!(written(&kept), codexs);
    assert_eq!(load(dir.path()), Some(kept));
}

fn config_with(provider: Provider, start: LaunchStart) -> RunnerConfig {
    let launch = LaunchChoice {
        provider,
        ..LaunchChoice::default()
    };
    RunnerConfig::new(start, launch)
}

#[test]
fn a_conversation_with_codex_is_still_with_codex_after_a_restart() {
    let dir = tempfile::TempDir::new().unwrap();
    let restarted = |kept: &SavedConversation| {
        save(dir.path(), kept).unwrap();
        let read = load(dir.path()).unwrap();
        assert_eq!(read.last_known().provider, Provider::Codex);
        let again = read.resume_config().unwrap();
        assert_eq!(again.launch.provider, Provider::Codex);
        again
    };
    for start in [
        LaunchStart::New {
            session: SESSION.into(),
        },
        LaunchStart::Fork {
            session: SESSION.into(),
        },
    ] {
        let mut kept = SavedConversation::new(&config_with(Provider::Codex, start));
        let again = restarted(&kept);
        assert_eq!(again.start, kept.start, "nothing was said in it yet");
        assert!(again.has_stand_in());

        // Named by Codex since, and something said in it.
        kept.chats = vec![NEXT.into()];
        kept.resume = Some(NEXT.into());
        // Whom it is with is its start's to say, not what it last ran with.
        kept.last = Some(LaunchChoice {
            mode: Some(PermissionModeId::Auto),
            ..LaunchChoice::default()
        });
        let again = restarted(&kept);
        assert_eq!(again.start.session(), NEXT);
        assert!(!again.has_stand_in());
    }
}

/// A turn may have begun in it that nobody heard of: Codex's server is asked for it by the name
/// it gave it, and a restart starts it anew only where that has nothing of it.
#[test]
fn a_new_conversation_codex_named_goes_by_that_name_before_anything_was_heard_in_it() {
    let new = || LaunchStart::New {
        session: SESSION.into(),
    };
    let mut kept = SavedConversation::new(&config_with(Provider::Codex, new()));
    assert_eq!(kept.resume_config().unwrap().named, None);
    kept.chats = vec![NEXT.into()];
    let again = kept.resume_config().unwrap();
    assert_eq!(again.start, new());
    assert_eq!(again.named.as_deref(), Some(NEXT));
    assert!(!again.has_stand_in());
    assert_eq!(SavedConversation::new(&again).chats, kept.chats);
    // Heard of, it is any other.
    kept.resume = Some(NEXT.into());
    assert_eq!(kept.resume_config().unwrap().named, None);

    // Claude's is the one it was asked for, whatever it went on as.
    let mut kept = SavedConversation::new(&config_with(Provider::Claude, new()));
    kept.chats.push(NEXT.into());
    assert_eq!(kept.resume_config().unwrap().named, None);
}

/// Codex names each conversation itself, so a new one with it has no id of its own yet, as a
/// fork has none; one taken up has its own.
#[test]
fn a_fork_and_a_new_conversation_with_codex_begin_under_a_stand_in() {
    let session = || SESSION.to_owned();
    for (start, with_claude, with_codex) in [
        (LaunchStart::New { session: session() }, false, true),
        (LaunchStart::Fork { session: session() }, true, true),
        (LaunchStart::Resume { session: session() }, false, false),
    ] {
        let has_stand_in = |provider| config_with(provider, start.clone()).has_stand_in();
        assert_eq!(has_stand_in(Provider::Claude), with_claude, "{start:?}");
        assert_eq!(has_stand_in(Provider::Codex), with_codex, "{start:?}");
    }
}

/// What a phone takes a conversation up in: the mode and model it last ran with, kept beside
/// the start's own, whose mode [繼續] still starts from; an older file has only the start's.
#[test]
fn keeps_the_mode_and_model_it_last_ran_with_apart_from_how_it_started() {
    let dir = tempfile::TempDir::new().unwrap();
    let mut kept = saved();
    assert_eq!(
        kept.last_known().mode,
        Some(PermissionModeId::Plan),
        "only the start's"
    );
    kept.last = Some(LaunchChoice {
        mode: Some(PermissionModeId::Auto),
        model: Some("opus".into()),
        ..LaunchChoice::default()
    });
    save(dir.path(), &kept).unwrap();
    let read = load(dir.path()).unwrap();
    let last = read.last_known();
    assert_eq!(last.mode, Some(PermissionModeId::Auto));
    assert_eq!(last.model.as_deref(), Some("opus"));
    assert_eq!(
        last.effort.as_deref(),
        Some("xhigh"),
        "the start's where it said none"
    );
    let again = read.resume_config().unwrap();
    assert_eq!(
        again.launch.mode,
        Some(PermissionModeId::Plan),
        "[繼續] as it started"
    );
    assert_eq!(again.launch.model, None, "it named none: the session's own");
}

/// Such as one that moved to a worktree on the model picked where it began, and was switched since.
#[test]
fn goes_on_with_the_model_picked_last_where_its_start_named_one() {
    let mut kept = saved();
    kept.launch.model = Some("sonnet".into());
    let model = |kept: &SavedConversation| kept.resume_config().unwrap().launch.model;
    assert_eq!(model(&kept).as_deref(), Some("sonnet"));
    kept.last = Some(LaunchChoice {
        mode: Some(PermissionModeId::Plan),
        ..LaunchChoice::default()
    });
    assert_eq!(model(&kept).as_deref(), Some("sonnet"));
    kept.last.as_mut().unwrap().model = Some("opus".into());
    assert_eq!(model(&kept).as_deref(), Some("opus"));
}

#[test]
fn goes_on_at_the_speed_chosen_last() {
    let mut kept = saved();
    let tiers = |kept: &SavedConversation| {
        let again = kept.resume_config().unwrap().launch.tier;
        (kept.last_known().tier, again)
    };
    let both = |tier: &str| (Some(tier.to_owned()), Some(tier.to_owned()));
    assert_eq!(tiers(&kept), (None, None));
    kept.launch.tier = Some("priority".into());
    assert_eq!(tiers(&kept), both("priority"));
    kept.last = Some(LaunchChoice::default());
    assert_eq!(tiers(&kept), both("priority"));
    kept.last.as_mut().unwrap().tier = Some("default".into());
    assert_eq!(tiers(&kept), both("default"));
}
