//! What a conversation runs on, from its opening through its turns, and what its opener asks for.

use pretty_assertions::assert_eq;

use super::*;
use crate::conversation::SwitchPart;
use crate::conversation::SwitchStanding::{
    Already, Done, LeftOut, NotOffered, Overridden, Waiting,
};

type Mode = PermissionModeId;

fn choice(id: &str, efforts: &[&str]) -> ModelChoice {
    ModelChoice {
        id: id.to_owned(),
        label: id.to_owned(),
        efforts: Some(efforts.iter().map(|level| (*level).to_owned()).collect()),
        ..ModelChoice::default()
    }
}

fn offered() -> Vec<ModelChoice> {
    let sol = choice("sol", &["low", "medium", "high", "xhigh", "max", "ultra"]);
    vec![
        ModelChoice {
            model: Some("gpt-6.2-sol".to_owned()),
            ..sol
        },
        choice("gpt-6-luna", &["low", "medium", "high", "xhigh", "max"]),
        choice("gpt-5.5", &["low", "medium", "high", "xhigh"]),
    ]
}

/// What `thread/start`, `thread/resume` and `thread/fork` answer.
fn answer(policy: &str, sandbox: &str) -> Value {
    json!({
        "model": "gpt-5.5",
        "modelProvider": "mock",
        "serviceTier": null,
        "cwd": "/home/lab/work",
        "approvalPolicy": policy,
        "approvalsReviewer": "user",
        "sandbox": { "type": sandbox },
        "reasoningEffort": "medium",
    })
}

fn asked(mode: Option<Mode>, model: Option<&str>, effort: Option<&str>) -> Controls {
    let word = |word: Option<&str>| word.map(str::to_owned);
    Controls::new(mode, word(model), word(effort), None, offered())
}

fn chosen() -> Controls {
    asked(Some(Mode::Default), Some("gpt-5.5"), Some("medium"))
}

/// A turn of ours runs on what [`chosen`] has.
fn working() -> Controls {
    let mut controls = chosen();
    controls.turn_settings();
    controls.turn_started(true);
    controls
}

fn parts(mode: Option<Mode>, model: Option<&str>, effort: Option<&str>) -> Switching {
    Switching {
        mode,
        model: model.map(str::to_owned),
        effort: effort.map(str::to_owned),
    }
}

/// What the view has as in force.
fn now(controls: &Controls) -> Switching {
    let view = controls.view();
    Switching {
        mode: view.mode,
        model: view.model,
        effort: view.effort,
    }
}

fn switching(controls: &Controls) -> Switching {
    controls.view().switching.unwrap_or_default()
}

fn is_refused(result: Result<(), CommandRefused>) -> bool {
    matches!(result, Err(CommandRefused::NotOffered))
}

/// What the conversation this one was opened from asks for, its models from its own menu.
fn wish(model: Option<&str>, effort: Option<&str>) -> WantedSwitch {
    WantedSwitch {
        model: model.map(str::to_owned),
        effort: effort.map(str::to_owned),
        is_from_menu: true,
    }
}

/// How the model and the effort of the last wish stand.
fn standing(controls: &Controls) -> (Option<SwitchStanding>, Option<SwitchStanding>) {
    let report = controls.switch_report().cloned().unwrap_or_default();
    let of = |part: Option<SwitchPart>| part.map(|part| part.standing);
    (of(report.model), of(report.effort))
}

#[test]
fn starts_on_what_it_was_asked_to() {
    let controls = chosen();
    let view = controls.view();
    assert_eq!(
        now(&controls),
        parts(Some(Mode::Default), Some("gpt-5.5"), Some("medium"))
    );
    assert_eq!(
        view.modes,
        [Mode::Default, Mode::AcceptEdits, Mode::Plan, Mode::Bypass]
    );
    assert_eq!(view.models, offered());
    assert_eq!(view.efforts, ["low", "medium", "high", "xhigh"]);
    assert_eq!(view.picked_model.as_deref(), Some("gpt-5.5"));
    assert_eq!(view.switching, None);
    assert!(view.model_options.is_empty());
}

#[test]
fn does_not_guess_before_it_is_opened() {
    for controls in [Controls::default(), asked(None, Some(""), Some(""))] {
        assert_eq!(now(&controls), Switching::default());
        assert!(controls.view().efforts.is_empty());
        assert_eq!(controls.view().picked_model, None);
    }
}

#[test]
fn what_nobody_chose_is_as_the_server_says() {
    let mut controls = asked(None, None, None);
    controls.on_opened(&answer("never", "dangerFullAccess"));
    assert_eq!(
        now(&controls),
        parts(Some(Mode::Bypass), Some("gpt-5.5"), Some("medium"))
    );
    assert_eq!(controls.view().picked_model, None);
    // It may be another over the next connection.
    let mut other = answer("on-request", "workspaceWrite");
    other["model"] = json!("gpt-6-luna");
    other["reasoningEffort"] = json!(null);
    controls.on_opened(&other);
    assert_eq!(
        now(&controls),
        parts(Some(Mode::AcceptEdits), Some("gpt-6-luna"), None)
    );
}

#[test]
fn what_was_chosen_stays_whatever_the_server_says() {
    let mut controls = asked(Some(Mode::AcceptEdits), Some("gpt-6-luna"), Some("max"));
    controls.on_opened(&answer("never", "dangerFullAccess"));
    assert_eq!(
        now(&controls),
        parts(Some(Mode::AcceptEdits), Some("gpt-6-luna"), Some("max"))
    );
}

#[test]
fn a_mode_there_is_not_is_the_strictest() {
    for mode in [Mode::Auto, Mode::Unknown] {
        let mut controls = asked(Some(mode), None, None);
        controls.on_opened(&answer("never", "dangerFullAccess"));
        assert_eq!(controls.view().mode, Some(Mode::Default));
    }
    let mut controls = asked(None, None, None);
    controls.on_opened(&answer("never", "workspaceWrite"));
    assert_eq!(controls.view().mode, Some(Mode::Default));
    assert_eq!(controls.turn_settings()["approvalPolicy"], "on-request");
}

/// How the server says that a conversation plans, or that it does not.
fn settings(way: &str) -> Value {
    let named = json!({ "model": "gpt-5.5", "reasoning_effort": null });
    json!({ "collaborationMode": { "mode": way, "settings": named } })
}

/// Which way of working the next turn is told; none where it is not told any.
fn next_way(controls: &mut Controls) -> Option<Value> {
    controls.turn_settings().remove("collaborationMode")
}

#[test]
fn a_turn_that_plans_is_told_so_and_the_one_after_it_that_it_does_not() {
    let mut controls = chosen();
    assert_eq!(next_way(&mut controls), None, "it never planned");
    controls.set_mode(Mode::Plan).unwrap();
    let told = json!({
        "mode": "plan",
        "settings": {
            "model": "gpt-5.5",
            "reasoning_effort": "medium",
            "developer_instructions": null,
        },
    });
    assert_eq!(next_way(&mut controls), Some(told.clone()));
    controls.on_settings(&json!({ "threadSettings": settings("plan") }));
    // Every time: it may be a copy, which does not plan.
    assert_eq!(next_way(&mut controls), Some(told));
    controls.set_mode(Mode::AcceptEdits).unwrap();
    // Until the server says that it is so, as the turn may not have come through.
    for _ in 0..2 {
        let way = next_way(&mut controls).expect("a way of working");
        assert_eq!(way["mode"], "default");
        assert_eq!(way["settings"]["reasoning_effort"], "medium");
    }
    controls.on_settings(&json!({ "threadSettings": settings("default") }));
    assert_eq!(next_way(&mut controls), None);
}

#[test]
fn a_model_that_plans_goes_by_its_official_name() {
    let mut controls = chosen();
    controls.set_mode(Mode::Plan).unwrap();
    controls.set_model("sol").unwrap();
    controls.set_effort("max").unwrap();
    let way = next_way(&mut controls).expect("a way of working");
    assert_eq!(way["settings"]["model"], "gpt-6.2-sol");
    assert_eq!(way["settings"]["reasoning_effort"], "max");
}

#[test]
fn a_conversation_that_planned_elsewhere_goes_on_planning_unless_told_otherwise() {
    let mut planned = answer("on-request", "workspaceWrite");
    planned["collaborationMode"] = settings("plan")["collaborationMode"].clone();
    let mut controls = asked(None, None, None);
    controls.on_opened(&planned);
    assert_eq!(controls.view().mode, Some(Mode::Plan));
    assert_eq!(next_way(&mut controls).expect("a way")["mode"], "plan");
    let turn = controls.turn_settings();
    assert_eq!(turn["sandboxPolicy"], json!({ "type": "readOnly" }));

    let mut controls = asked(Some(Mode::Default), None, None);
    assert!(!controls.is_planning());
    controls.on_opened(&planned);
    assert!(controls.is_planning());
    assert_eq!(controls.view().mode, Some(Mode::Default));
    assert_eq!(next_way(&mut controls).expect("a way")["mode"], "default");
    // Whatever else a change of the settings says, or says nothing.
    controls.on_settings(&json!({ "threadId": "thread-main" }));
    assert!(controls.is_planning());
    controls.on_settings(&json!({ "threadSettings": { "model": "gpt-5.5" } }));
    assert!(!controls.is_planning());
}

#[test]
fn nothing_is_said_of_planning_before_the_model_is_known() {
    let mut controls = asked(Some(Mode::Plan), None, None);
    assert_eq!(next_way(&mut controls), None);
    controls.on_opened(&answer("on-request", "readOnly"));
    assert_eq!(next_way(&mut controls).expect("a way")["mode"], "plan");
}

#[test]
fn a_choice_at_rest_is_in_force_at_once() {
    let mut controls = chosen();
    controls.set_mode(Mode::Bypass).unwrap();
    controls.set_model("gpt-6-luna").unwrap();
    controls.set_effort("max").unwrap();
    assert_eq!(
        now(&controls),
        parts(Some(Mode::Bypass), Some("gpt-6-luna"), Some("max"))
    );
    let view = controls.view();
    assert_eq!(view.switching, None);
    assert_eq!(view.picked_model.as_deref(), Some("gpt-6-luna"));
    assert_eq!(view.efforts, ["low", "medium", "high", "xhigh", "max"]);
}

#[test]
fn a_choice_while_a_turn_runs_is_in_force_after_it() {
    let mut controls = working();
    controls.set_mode(Mode::Bypass).unwrap();
    controls.set_model("gpt-6-luna").unwrap();
    let view = controls.view();
    assert_eq!(
        now(&controls),
        parts(Some(Mode::Default), Some("gpt-5.5"), Some("medium"))
    );
    assert_eq!(view.picked_model.as_deref(), Some("gpt-5.5"));
    // The effort is the same, and those to choose from are the next model's.
    assert_eq!(
        switching(&controls),
        parts(Some(Mode::Bypass), Some("gpt-6-luna"), None)
    );
    assert_eq!(view.efforts, ["low", "medium", "high", "xhigh", "max"]);
    controls.turn_ended();
    assert_eq!(
        now(&controls),
        parts(Some(Mode::Bypass), Some("gpt-6-luna"), Some("medium"))
    );
    assert_eq!(controls.view().switching, None);
}

#[test]
fn a_choice_taken_back_waits_for_nothing() {
    let mut controls = working();
    controls.set_mode(Mode::Bypass).unwrap();
    controls.set_effort("high").unwrap();
    controls.set_mode(Mode::Default).unwrap();
    assert_eq!(switching(&controls), parts(None, None, Some("high")));
    controls.set_effort("medium").unwrap();
    assert_eq!(controls.view().switching, None);
}

#[test]
fn a_turn_runs_on_what_went_with_it() {
    let mut controls = chosen();
    controls.turn_settings();
    // The server takes a while to begin it.
    controls.set_mode(Mode::Bypass).unwrap();
    controls.turn_started(true);
    // Told again, by whatever is heard of it next.
    controls.turn_started(true);
    controls.turn_started(false);
    assert_eq!(controls.view().mode, Some(Mode::Default));
    assert_eq!(switching(&controls), parts(Some(Mode::Bypass), None, None));
    controls.turn_ended();
    assert_eq!(controls.view().mode, Some(Mode::Bypass));
    controls.turn_started(true);
    assert_eq!(controls.view().mode, Some(Mode::Bypass), "nothing went");
}

#[test]
fn somebody_elses_turn_shows_what_the_next_message_goes_with() {
    let mut controls = chosen();
    controls.turn_settings();
    controls.turn_started(false);
    controls.set_mode(Mode::AcceptEdits).unwrap();
    assert_eq!(controls.view().mode, Some(Mode::AcceptEdits));
    assert_eq!(controls.view().switching, None);
    // It turns out to be ours.
    controls.turn_started(true);
    assert_eq!(controls.view().mode, Some(Mode::Default));
    assert_eq!(switching(&controls).mode, Some(Mode::AcceptEdits));
}

#[test]
fn a_turn_the_server_moves_to_another_model_shows_that() {
    let moved = |model: &str| {
        json!({
            "threadId": "thread-main",
            "turnId": "turn-1",
            "fromModel": "gpt-5.5",
            "toModel": model,
            "reason": "highRiskCyberActivity",
        })
    };
    let mut controls = working();
    controls.on_rerouted(&moved(""));
    assert_eq!(controls.view().model.as_deref(), Some("gpt-5.5"));
    controls.on_rerouted(&moved("gpt-6-luna"));
    let view = controls.view();
    assert_eq!(view.model.as_deref(), Some("gpt-6-luna"));
    assert_eq!(view.picked_model, None);
    assert_eq!(view.switching, None);
    // To choose the one it runs on switches nothing now.
    controls.set_model("gpt-6-luna").unwrap();
    assert_eq!(controls.view().switching, None);
    controls.set_model("gpt-5.5").unwrap();
    controls.turn_ended();
    assert_eq!(controls.view().model.as_deref(), Some("gpt-5.5"));
    assert_eq!(controls.view().picked_model.as_deref(), Some("gpt-5.5"));
    // Without a turn there is nothing to move.
    controls.on_rerouted(&moved("gpt-6-luna"));
    assert_eq!(controls.view().model.as_deref(), Some("gpt-5.5"));
}

#[test]
fn what_is_not_offered_is_turned_down_and_changes_nothing() {
    let mut controls = working();
    for mode in [Mode::Auto, Mode::Unknown] {
        assert!(is_refused(controls.set_mode(mode)), "{mode:?}");
    }
    for model in ["", "opus", "gpt-5.2"] {
        assert!(is_refused(controls.set_model(model)), "{model}");
    }
    for level in ["", "max", "persistent"] {
        assert!(is_refused(controls.set_effort(level)), "{level}");
    }
    assert_eq!(
        now(&controls),
        parts(Some(Mode::Default), Some("gpt-5.5"), Some("medium"))
    );
    assert_eq!(controls.view().switching, None);
}

#[test]
fn takes_any_model_and_effort_while_there_is_no_list() {
    let mut controls = Controls::default();
    controls.on_opened(&answer("on-request", "readOnly"));
    controls.set_model("gpt-7").unwrap();
    controls.set_effort("persistent").unwrap();
    assert_eq!(
        now(&controls),
        parts(Some(Mode::Default), Some("gpt-7"), Some("persistent"))
    );
    assert!(controls.view().efforts.is_empty());
}

#[test]
fn a_model_goes_by_its_official_name_and_is_picked_as_it_was_spelled() {
    for name in ["sol", "gpt-6.2-sol"] {
        let mut controls = chosen();
        controls.set_model(name).unwrap();
        let view = controls.view();
        assert_eq!(view.model.as_deref(), Some("gpt-6.2-sol"));
        assert_eq!(view.picked_model.as_deref(), Some(name));
        assert_eq!(controls.turn_settings()["model"], "gpt-6.2-sol");
        assert_eq!(controls.thread_settings()["model"], "gpt-6.2-sol");
        controls.turn_started(true);
        controls.set_model("sol").unwrap();
        assert_eq!(controls.view().switching, None, "the same model");
    }
}

#[test]
fn another_model_keeps_the_effort_or_takes_the_nearest_it_has() {
    let mut controls = asked(None, Some("sol"), Some("ultra"));
    for (model, level) in [
        ("sol", "ultra"),
        ("gpt-6-luna", "max"),
        ("gpt-5.5", "xhigh"),
        ("sol", "xhigh"),
    ] {
        controls.set_model(model).unwrap();
        assert_eq!(now(&controls).effort.as_deref(), Some(level), "{model}");
    }
    // One it cannot place goes along no more.
    let mut controls = asked(None, Some("gpt-5.5"), Some("persistent"));
    assert_eq!(now(&controls).effort, None);
    assert_eq!(controls.turn_settings().get("effort"), None);
}

#[test]
fn an_effort_chosen_before_the_model_was_known_is_fitted_to_it() {
    let mut controls = asked(None, None, Some("ultra"));
    assert_eq!(now(&controls), parts(None, None, Some("ultra")));
    controls.on_opened(&answer("on-request", "readOnly"));
    assert_eq!(now(&controls).effort.as_deref(), Some("xhigh"));
}

#[test]
fn another_list_leaves_what_was_chosen() {
    let mut controls = chosen();
    controls.offer(vec![choice("gpt-6-luna", &["low"])]);
    assert_eq!(
        now(&controls),
        parts(Some(Mode::Default), Some("gpt-5.5"), Some("medium"))
    );
    let view = controls.view();
    assert_eq!(view.models.len(), 1);
    assert!(view.efforts.is_empty());
    assert!(is_refused(controls.set_model("gpt-5.5")));
}

#[test]
fn opens_a_conversation_with_what_is_known() {
    let mut controls = asked(None, None, None);
    assert_eq!(
        Value::Object(controls.thread_settings()),
        json!({ "approvalsReviewer": "user" })
    );
    // The model is the server's own as long as nobody chose one.
    controls.on_opened(&answer("on-request", "readOnly"));
    assert_eq!(
        Value::Object(controls.thread_settings()),
        json!({
            "approvalPolicy": "on-request",
            "approvalsReviewer": "user",
            "sandbox": "read-only",
        })
    );
    controls.set_mode(Mode::Bypass).unwrap();
    controls.set_model("gpt-6-luna").unwrap();
    assert_eq!(
        Value::Object(controls.thread_settings()),
        json!({
            "approvalPolicy": "never",
            "approvalsReviewer": "user",
            "sandbox": "danger-full-access",
            "model": "gpt-6-luna",
        })
    );
}

#[test]
fn starts_a_turn_with_all_of_it() {
    assert_eq!(
        Value::Object(Controls::default().turn_settings()),
        json!({
            "approvalPolicy": "on-request",
            "approvalsReviewer": "user",
            "sandboxPolicy": { "type": "readOnly" },
        })
    );
    // What the server told goes along as well.
    let mut controls = asked(None, None, None);
    controls.on_opened(&answer("on-request", "workspaceWrite"));
    assert_eq!(
        Value::Object(controls.turn_settings()),
        json!({
            "approvalPolicy": "on-request",
            "approvalsReviewer": "user",
            "sandboxPolicy": { "type": "workspaceWrite", "networkAccess": false },
            "model": "gpt-5.5",
            "effort": "medium",
        })
    );
}

#[test]
fn a_wish_at_rest_is_met_at_once() {
    let mut controls = chosen();
    for (model, effort, stands) in [
        (
            Some("gpt-5.5"),
            Some("medium"),
            (Some(Already), Some(Already)),
        ),
        (Some("gpt-5.5"), Some("high"), (Some(Already), Some(Done))),
        (Some("gpt-6-luna"), Some("high"), (Some(Done), Some(Done))),
        (None, Some("max"), (None, Some(Done))),
    ] {
        controls.want(wish(model, effort));
        assert_eq!(standing(&controls), stands, "{model:?} {effort:?}");
        assert_eq!(controls.unmet_switch(), None);
    }
    assert_eq!(
        now(&controls),
        parts(Some(Mode::Default), Some("gpt-6-luna"), Some("max"))
    );
}

#[test]
fn a_wish_while_a_turn_runs_waits_for_its_end() {
    let mut controls = working();
    controls.want(wish(Some("gpt-6-luna"), Some("max")));
    assert_eq!(standing(&controls), (Some(Waiting), Some(Waiting)));
    assert_eq!(controls.unmet_switch(), controls.switch_report());
    assert_eq!(
        now(&controls),
        parts(Some(Mode::Default), Some("gpt-5.5"), Some("medium"))
    );
    assert_eq!(
        switching(&controls),
        parts(None, Some("gpt-6-luna"), Some("max"))
    );
    controls.turn_ended();
    assert_eq!(standing(&controls), (Some(Done), Some(Done)));
    assert_eq!(controls.unmet_switch(), None);
    assert_eq!(controls.take_failed_switch(), None);
    assert_eq!(
        now(&controls),
        parts(Some(Mode::Default), Some("gpt-6-luna"), Some("max"))
    );
}

#[test]
fn a_wish_for_what_is_not_offered_is_turned_down_at_once() {
    for (model, effort, stands) in [
        (
            Some("opus"),
            Some("high"),
            (Some(NotOffered), Some(LeftOut)),
        ),
        (Some("opus"), None, (Some(NotOffered), None)),
        (None, Some("ultra"), (None, Some(NotOffered))),
        (
            Some("gpt-5.5"),
            Some("max"),
            (Some(Already), Some(NotOffered)),
        ),
    ] {
        let mut controls = working();
        controls.want(wish(model, effort));
        assert_eq!(standing(&controls), stands, "{model:?} {effort:?}");
        assert_eq!(controls.view().switching, None);
        controls.turn_ended();
        assert!(controls.unmet_switch().is_some());
        // Whoever asked was told so in the answer.
        assert_eq!(controls.take_failed_switch(), None);
        assert_eq!(
            now(&controls),
            parts(Some(Mode::Default), Some("gpt-5.5"), Some("medium"))
        );
    }
}

#[test]
fn a_model_the_opener_itself_runs_on_needs_no_list() {
    let mut controls = chosen();
    controls.want(WantedSwitch {
        is_from_menu: false,
        ..wish(Some("gpt-5.2"), None)
    });
    assert_eq!(standing(&controls), (Some(Done), None));
    assert_eq!(controls.view().model.as_deref(), Some("gpt-5.2"));
}

#[test]
fn what_the_person_picks_comes_before_a_wish_that_waits() {
    type Pick = fn(&mut Controls) -> Result<(), CommandRefused>;
    let picks: [Pick; 2] = [
        |controls| controls.set_model("sol"),
        |controls| controls.set_effort("high"),
    ];
    let after = [("gpt-6.2-sol", "medium"), ("gpt-5.5", "high")];
    for (pick, (model, effort)) in picks.into_iter().zip(after) {
        let mut controls = working();
        controls.want(wish(Some("gpt-6-luna"), Some("max")));
        pick(&mut controls).unwrap();
        assert_eq!(standing(&controls), (Some(Overridden), Some(Overridden)));
        controls.turn_ended();
        assert!(controls.unmet_switch().is_some());
        assert_eq!(controls.take_failed_switch(), None);
        assert_eq!(
            now(&controls),
            parts(Some(Mode::Default), Some(model), Some(effort))
        );
    }
    // The very thing that was wished for is no loss.
    let mut controls = working();
    controls.want(wish(Some("gpt-6-luna"), None));
    controls.set_model("gpt-6-luna").unwrap();
    assert_eq!(standing(&controls), (Some(Overridden), None));
    assert_eq!(controls.unmet_switch(), None);
}

#[test]
fn a_wish_goes_on_waiting_beside_another_mode_and_a_pick_turned_down() {
    let mut controls = working();
    controls.want(wish(Some("gpt-6-luna"), Some("max")));
    controls.set_mode(Mode::Bypass).unwrap();
    assert!(is_refused(controls.set_model("opus")));
    assert!(is_refused(controls.set_effort("ultra")));
    assert_eq!(standing(&controls), (Some(Waiting), Some(Waiting)));
    assert_eq!(
        switching(&controls),
        parts(Some(Mode::Bypass), Some("gpt-6-luna"), Some("max"))
    );
}

#[test]
fn a_wish_that_fails_after_it_was_to_wait_is_told_once() {
    let mut controls = working();
    controls.want(wish(Some("gpt-6-luna"), Some("max")));
    controls.offer(vec![choice("gpt-5.5", &["low", "medium"])]);
    assert_eq!(controls.take_failed_switch(), None);
    controls.turn_ended();
    assert_eq!(standing(&controls), (Some(NotOffered), Some(LeftOut)));
    let failed = controls.take_failed_switch();
    assert!(failed.is_some());
    assert_eq!(failed.as_ref(), controls.switch_report());
    assert_eq!(controls.take_failed_switch(), None);
    assert_eq!(
        now(&controls),
        parts(Some(Mode::Default), Some("gpt-5.5"), Some("medium"))
    );
    // A newer wish leaves nothing to tell of the one before.
    let mut controls = working();
    controls.want(wish(Some("gpt-6-luna"), None));
    controls.offer(vec![choice("gpt-5.5", &["low", "medium"])]);
    controls.turn_ended();
    controls.want(wish(None, Some("low")));
    assert_eq!(controls.take_failed_switch(), None);
    assert_eq!(standing(&controls), (None, Some(Done)));
}

#[test]
fn tells_whether_a_wish_would_change_anything() {
    for (model, effort, differs) in [
        (None, None, false),
        (Some("sol"), Some("medium"), false),
        (Some("gpt-6.2-sol"), None, false),
        (Some("gpt-6-luna"), None, true),
        (Some("sol"), Some("high"), true),
        (None, Some("high"), true),
    ] {
        let controls = asked(None, Some("sol"), Some("medium"));
        assert_eq!(
            controls.differs_from(&wish(model, effort)),
            differs,
            "{model:?} {effort:?}"
        );
        // What is not known is no difference.
        assert!(!Controls::default().differs_from(&wish(model, effort)));
    }
    let mut controls = working();
    controls.want(wish(Some("gpt-6-luna"), None));
    assert!(!controls.differs_from(&wish(Some("gpt-6-luna"), None)));
}

#[test]
fn hands_on_what_it_runs_on_itself() {
    let own = |model: &str, effort: &str, is_from_menu: bool| WantedSwitch {
        is_from_menu,
        ..wish(Some(model), Some(effort))
    };
    let controls = asked(None, Some("gpt-6.2-sol"), Some("ultra"));
    assert_eq!(controls.own_choice(), own("sol", "ultra", true));
    let controls = asked(None, Some("gpt-5.2"), Some("high"));
    assert_eq!(controls.own_choice(), own("gpt-5.2", "high", false));
    assert_eq!(Controls::default().own_choice(), WantedSwitch::default());
    // What it was asked to switch to is not its own before it does.
    let mut controls = working();
    controls.want(wish(Some("gpt-6-luna"), Some("max")));
    assert_eq!(controls.own_choice(), own("gpt-5.5", "medium", true));
    controls.turn_ended();
    assert_eq!(controls.own_choice(), own("gpt-6-luna", "max", true));
}
