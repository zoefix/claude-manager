//! The speeds beside a model's standard one. The server calls them service tiers, keeps the one a
//! turn named for the turns after it, and takes one the model does not list without a word.

use cm_chat_proto::desktop::DesktopModes;
use cm_chat_proto::{ModelTier, STANDARD_TIER};
use serde_json::Value;

use super::models::Offered;
use super::{Controls, Run, Setting};
use crate::codex::wire::text;
use crate::conversation::CommandRefused;

/// The speed `settings` have a conversation at; none for the standard one.
pub(super) fn told(settings: &Value) -> Option<String> {
    let tier = text(settings, "serviceTier")?;
    (!tier.is_empty() && tier != STANDARD_TIER).then(|| tier.to_owned())
}

/// The choice kept from before, as [`Controls::chosen_tier`] gives it.
pub(super) fn kept(tier: Option<String>) -> Setting<String> {
    match tier.filter(|tier| !tier.is_empty()) {
        None => Setting::default(),
        Some(tier) => Setting {
            value: Some(tier).filter(|tier| tier != STANDARD_TIER),
            is_chosen: true,
        },
    }
}

impl Offered {
    fn tiers(&self, name: &str) -> &[ModelTier] {
        self.row(name).map_or(&[], |row| &row.tiers)
    }

    /// The speed `run` goes at: none for the standard one, as its model has no other or nobody
    /// asked for one.
    pub(super) fn tier_of<'a>(&self, run: &'a Run) -> Option<&'a str> {
        let tier = run.tier.value.as_deref()?;
        let model = run.model.value.as_deref();
        let is_missing = model.is_some_and(|model| {
            self.row(model).is_some() && !self.tiers(model).iter().any(|row| row.id == tier)
        });
        (!is_missing).then_some(tier)
    }
}

impl Controls {
    /// One of the speeds the model lists, or [`STANDARD_TIER`]. It stays chosen for the models
    /// after it, those without it in between too.
    pub(crate) fn set_tier(&mut self, tier: &str) -> Result<(), CommandRefused> {
        if tier == STANDARD_TIER {
            self.run.tier.choose(None);
            return Ok(());
        }
        let next = self.next();
        let is_listed = next.model.value.as_deref().is_some_and(|model| {
            let tiers = self.offered.tiers(model);
            tiers.iter().any(|row| row.id == tier)
        });
        if !is_listed {
            return Err(CommandRefused::NotOffered);
        }
        self.run.tier.choose(Some(tier.to_owned()));
        Ok(())
    }

    /// The speed the person chose, [`STANDARD_TIER`] too; none while nobody did.
    pub(crate) fn chosen_tier(&self) -> Option<&str> {
        let tier = &self.run.tier;
        let chosen = tier.value.as_deref().unwrap_or(STANDARD_TIER);
        tier.is_chosen.then_some(chosen)
    }

    /// The speeds for the desktop's panel: what the next message can go at, what it goes at, and
    /// whether the turn that runs goes at another.
    pub(crate) fn desktop_modes(&self) -> DesktopModes {
        let next = self.next();
        let tiers = next.model.value.as_deref();
        let tiers = tiers.map_or(&[][..], |model| self.offered.tiers(model));
        let tier = self.offered.tier_of(&next);
        let now = self.turn.as_ref().and_then(|turn| turn.run.as_ref());
        DesktopModes {
            tiers: tiers.to_vec(),
            tier: tier.map(str::to_owned),
            is_switching_tier: now.is_some_and(|now| self.offered.tier_of(now) != tier),
            ..DesktopModes::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use cm_chat_proto::ModelChoice;
    use pretty_assertions::assert_eq;
    use serde_json::json;

    use super::*;

    fn offered() -> Vec<ModelChoice> {
        let row = |id: &str, tiers: &[&str]| ModelChoice {
            id: id.to_owned(),
            label: id.to_owned(),
            tiers: tiers
                .iter()
                .map(|tier| ModelTier {
                    id: (*tier).to_owned(),
                    label: (*tier).to_owned(),
                    description: None,
                })
                .collect(),
            ..ModelChoice::default()
        };
        vec![
            row("gpt-5.5", &["priority", "flex"]),
            row("gpt-6-luna", &["flex"]),
            row("plain", &[]),
        ]
    }

    fn started(tier: Option<&str>) -> Controls {
        let model = Some("gpt-5.5".to_owned());
        Controls::new(None, model, None, tier.map(str::to_owned), offered())
    }

    /// What the next turn is told of its speed.
    fn sent(controls: &mut Controls) -> Option<Value> {
        controls.turn_settings().remove("serviceTier")
    }

    /// The speeds to choose from, the one the next message goes at, and whether the turn that
    /// runs goes at another.
    fn shown(controls: &Controls) -> (Vec<String>, Option<String>, bool) {
        let modes = controls.desktop_modes();
        let tiers = modes.tiers.into_iter().map(|tier| tier.id).collect();
        (tiers, modes.tier, modes.is_switching_tier)
    }

    fn both(tier: Option<&str>, is_switching: bool) -> (Vec<String>, Option<String>, bool) {
        let tiers = vec!["priority".to_owned(), "flex".to_owned()];
        (tiers, tier.map(str::to_owned), is_switching)
    }

    #[test]
    fn says_nothing_of_the_speed_until_somebody_chose_one() {
        let mut controls = started(None);
        assert_eq!(shown(&controls), both(None, false));
        assert_eq!(sent(&mut controls), None);
        controls.on_opened(&json!({ "model": "gpt-5.5", "serviceTier": "priority" }));
        assert_eq!(shown(&controls), both(Some("priority"), false));
        assert_eq!((sent(&mut controls), controls.chosen_tier()), (None, None));
        let standard = json!({ "threadSettings": { "serviceTier": null } });
        controls.on_settings(&standard);
        assert_eq!(shown(&controls), both(None, false));
    }

    #[test]
    fn goes_at_the_speed_that_was_chosen() {
        let mut controls = started(None);
        assert!(controls.set_tier("priority").is_ok());
        assert_eq!(controls.chosen_tier(), Some("priority"));
        assert_eq!(shown(&controls), both(Some("priority"), false));
        for _ in 0..2 {
            assert_eq!(sent(&mut controls), Some(json!("priority")));
        }
        assert!(controls.set_tier(STANDARD_TIER).is_ok());
        assert_eq!(controls.chosen_tier(), Some(STANDARD_TIER));
        assert_eq!(shown(&controls), both(None, false));
        assert_eq!(sent(&mut controls), Some(json!("default")));
    }

    #[test]
    fn takes_only_a_speed_the_next_model_has() {
        let mut controls = started(None);
        for tier in ["warp", "fast", "Priority"] {
            let refused = controls.set_tier(tier);
            assert!(matches!(refused, Err(CommandRefused::NotOffered)), "{tier}");
        }
        assert_eq!(controls.chosen_tier(), None);
        assert!(controls.set_model("plain").is_ok());
        assert_eq!(shown(&controls), (Vec::new(), None, false));
        assert!(controls.set_tier("flex").is_err());
        assert!(controls.set_tier(STANDARD_TIER).is_ok());
    }

    /// It stays chosen for the models that have it.
    #[test]
    fn a_model_without_it_goes_at_the_standard_speed() {
        let mut controls = started(Some("priority"));
        assert!(controls.set_model("gpt-6-luna").is_ok());
        let only = vec!["flex".to_owned()];
        assert_eq!(shown(&controls), (only, None, false));
        assert_eq!(sent(&mut controls), Some(json!("default")));
        assert_eq!(controls.chosen_tier(), Some("priority"));
        assert!(controls.set_model("gpt-5.5").is_ok());
        assert_eq!(sent(&mut controls), Some(json!("priority")));
    }

    #[test]
    fn a_turn_that_runs_keeps_its_speed() {
        let mut controls = started(None);
        controls.turn_settings();
        controls.turn_started(true);
        assert_eq!(shown(&controls), both(None, false));
        assert!(controls.set_tier("flex").is_ok());
        assert_eq!(shown(&controls), both(Some("flex"), true));
        controls.turn_ended();
        assert_eq!(shown(&controls), both(Some("flex"), false));
    }

    #[test]
    fn goes_on_with_the_choice_kept_from_before() {
        for (kept, goes_with) in [
            (None, None),
            (Some(""), None),
            (Some("default"), Some(json!("default"))),
            (Some("priority"), Some(json!("priority"))),
        ] {
            let mut controls = started(kept);
            let opened = json!({ "model": "gpt-5.5", "serviceTier": "flex" });
            controls.on_opened(&opened);
            assert_eq!(sent(&mut controls), goes_with, "{kept:?}");
            let chosen = kept.filter(|kept| !kept.is_empty());
            assert_eq!(controls.chosen_tier(), chosen);
        }
    }
}
