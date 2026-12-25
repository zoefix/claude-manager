//! The speeds beside the standard one: chosen in the panel, in force from the next message on, and
//! kept for whoever takes the conversation up.

mod codex_bed;

use cm_chat::codex::{CodexConfig, CodexStart};
use cm_chat::conversation::PersonMessages;
use cm_chat_proto::{ModelChoice, ModelTier};
use codex_bed::{Bed, MAIN, config, opened};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

const TURN: &str = "turn-0000000000000001";

fn asked_for(tier: Option<&str>) -> CodexConfig {
    let fast = ModelTier {
        id: "priority".to_owned(),
        label: "Fast".to_owned(),
        description: Some("1.5x speed, increased usage".to_owned()),
    };
    let row = |id: &str, tiers: &[ModelTier]| ModelChoice {
        id: id.to_owned(),
        label: id.to_owned(),
        tiers: tiers.to_vec(),
        ..ModelChoice::default()
    };
    CodexConfig {
        tier: tier.map(str::to_owned),
        models: vec![row("gpt-5.5", &[fast]), row("plain", &[])],
        ..config(CodexStart::New, PersonMessages::AfterTurn)
    }
}

fn open(tier: Option<&str>) -> Bed {
    let mut bed = Bed::with(asked_for(tier));
    bed.connect();
    bed.answer("thread/start", opened(MAIN, "idle", None));
    bed
}

/// The speeds on offer, the one the next message goes at, and whether the turn that runs goes at
/// another.
fn shown(bed: &Bed) -> (Vec<String>, Option<String>, bool) {
    let modes = bed.conversation.chat_desktop().modes;
    let tiers = modes.tiers.into_iter().map(|tier| tier.label).collect();
    (tiers, modes.tier, modes.is_switching_tier)
}

fn fast(tier: Option<&str>, is_switching: bool) -> (Vec<String>, Option<String>, bool) {
    (
        vec!["Fast".to_owned()],
        tier.map(str::to_owned),
        is_switching,
    )
}

fn speed_of_the_next(bed: &mut Bed, words: &str) -> Value {
    bed.send(words);
    let (_, asked) = bed.asked("turn/start");
    asked.get("serviceTier").cloned().unwrap_or_default()
}

#[test]
fn a_speed_chosen_during_a_turn_holds_from_the_next_message_on() {
    let mut bed = open(None);
    bed.runs("first", TURN);
    assert_eq!(shown(&bed), fast(None, false));
    let before = bed.conversation.desktop_revision();
    bed.press(json!({ "kind": "setTier", "tier": "priority" }));
    assert!(bed.conversation.desktop_revision() > before);
    assert_eq!(shown(&bed), fast(Some("priority"), true));
    assert_eq!(bed.conversation.chosen_tier(), Some("priority"));
    bed.turn_ended(MAIN, TURN, "completed");
    assert_eq!(shown(&bed), fast(Some("priority"), false));
    assert_eq!(speed_of_the_next(&mut bed, "second"), "priority");
}

/// The server keeps the last one it was told: the standard speed has to be named to it.
#[test]
fn the_standard_speed_is_chosen_like_any_other() {
    let mut bed = open(Some("priority"));
    assert_eq!(shown(&bed), fast(Some("priority"), false));
    bed.press(json!({ "kind": "setTier", "tier": "default" }));
    assert_eq!(shown(&bed), fast(None, false));
    assert_eq!(bed.conversation.chosen_tier(), Some("default"));
    assert_eq!(speed_of_the_next(&mut bed, "first"), "default");
}

#[test]
fn nothing_is_said_of_the_speed_where_nobody_chose_one() {
    let mut bed = open(None);
    assert_eq!(speed_of_the_next(&mut bed, "first"), Value::Null);
    assert_eq!(bed.conversation.chosen_tier(), None);
}

/// Compacting and reviewing run on it too.
#[test]
fn a_review_goes_at_the_speed_that_was_chosen() {
    let mut bed = open(Some("priority"));
    bed.send("/review");
    let (_, asked) = bed.asked("thread/settings/update");
    assert_eq!(asked["serviceTier"], "priority");
}
