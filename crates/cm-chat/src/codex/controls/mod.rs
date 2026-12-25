//! The mode, the model, the effort and the speed the next turn runs on, and those of the turn that
//! runs: every one goes along with the next `turn/start`, so a switch is in force from the
//! person's next message, and needs no answer of the server's.

mod models;
mod modes;
mod speed;
#[cfg(test)]
mod tests;
mod wanted;

use cm_chat_proto::{ChatControls, ModelChoice, PermissionModeId, STANDARD_TIER, Switching};
use serde_json::{Map, Value, json};

use super::wire::text;
use crate::conversation::{CommandRefused, SwitchReport, SwitchStanding, WantedSwitch};

use models::Offered;
pub use modes::OFFERED as MODES;
use wanted::Wanted;

/// One of the settings: as somebody chose it, else as the server told it.
#[derive(Debug, Clone)]
struct Setting<T> {
    value: Option<T>,
    /// No answer of the server's changes it any more.
    is_chosen: bool,
}

impl<T> Setting<T> {
    /// Chosen, where there is a value.
    fn given(value: Option<T>) -> Self {
        Self {
            is_chosen: value.is_some(),
            value,
        }
    }

    fn choose(&mut self, value: Option<T>) {
        self.value = value;
        self.is_chosen = true;
    }

    fn tell(&mut self, value: Option<T>) {
        if !self.is_chosen {
            self.value = value;
        }
    }
}

impl<T> Default for Setting<T> {
    fn default() -> Self {
        Self::given(None)
    }
}

/// What a turn runs on.
#[derive(Debug, Clone, Default)]
struct Run {
    mode: Setting<PermissionModeId>,
    /// In the spelling it was chosen or told in.
    model: Setting<String>,
    effort: Setting<String>,
    /// A speed beside the standard one, which has none.
    tier: Setting<String>,
}

impl Run {
    fn model(&self) -> Option<&str> {
        self.model.value.as_deref()
    }

    fn effort(&self) -> Option<&str> {
        self.effort.value.as_deref()
    }

    fn is_on(&self, model: &str, offered: &Offered) -> bool {
        self.model().is_some_and(|own| offered.is_same(own, model))
    }

    fn choose_model(&mut self, model: &str, offered: &Offered) {
        self.model.choose(Some(model.to_owned()));
        self.fit_effort(offered);
    }

    /// An effort the model does not take gives way to the nearest it does.
    fn fit_effort(&mut self, offered: &Offered) {
        let Some((model, level)) = self.model().zip(self.effort()) else {
            return;
        };
        if !offered.takes(model, level) {
            let nearest = offered.nearest(model, level);
            self.effort.choose(nearest);
        }
    }
}

/// The turn that runs.
#[derive(Debug, Clone, Default)]
struct Turn {
    /// What went with it; none for one of somebody else's.
    run: Option<Run>,
    /// The model the server moved it to.
    rerouted: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Controls {
    offered: Offered,
    /// What the next message goes with, but for what `wanted` still waits with.
    run: Run,
    /// What went with the last `turn/start`, for the turn that comes of it: more may be chosen
    /// before that begins.
    sent: Option<Run>,
    turn: Option<Turn>,
    wanted: Wanted,
    /// The server has the conversation plan, and goes on so until a turn is told otherwise.
    is_planning: bool,
}

impl Controls {
    /// As the conversation was asked to start; what it was not told, [`Self::on_opened`] tells.
    pub(crate) fn new(
        mode: Option<PermissionModeId>,
        model: Option<String>,
        effort: Option<String>,
        tier: Option<String>,
        models: Vec<ModelChoice>,
    ) -> Self {
        let named = |word: Option<String>| Setting::given(word.filter(|word| !word.is_empty()));
        let mut controls = Self {
            offered: Offered::new(models),
            run: Run {
                mode: Setting::given(mode.map(modes::or_strictest)),
                model: named(model),
                effort: named(effort),
                tier: speed::kept(tier),
            },
            ..Self::default()
        };
        controls.run.fit_effort(&controls.offered);
        controls
    }

    /// The answer to `thread/start`, `thread/resume` or `thread/fork`: what the conversation runs
    /// on where nobody chose.
    pub(crate) fn on_opened(&mut self, answer: &Value) {
        let told = |key: &str| text(answer, key).map(str::to_owned);
        self.is_planning = modes::is_planning(answer);
        self.run.mode.tell(Some(modes::opened_in(answer)));
        self.run.model.tell(told("model"));
        self.run.effort.tell(told("reasoningEffort"));
        self.run.tier.tell(speed::told(answer));
        if self.run.effort.is_chosen {
            // It may have been chosen before the model was known.
            self.run.fit_effort(&self.offered);
        }
    }

    /// `thread/settings/updated`: whoever changed them.
    pub(crate) fn on_settings(&mut self, params: &Value) {
        if let Some(settings) = params.get("threadSettings") {
            self.is_planning = modes::is_planning(settings);
            self.run.tier.tell(speed::told(settings));
        }
    }

    /// Whether a plan would be carried out only on the person's word: the server plans, or the
    /// next message has it do so.
    pub(crate) fn is_planning(&self) -> bool {
        self.is_planning || self.mode() == Some(PermissionModeId::Plan)
    }

    /// What the next message goes in.
    pub(crate) fn mode(&self) -> Option<PermissionModeId> {
        self.run.mode.value
    }

    /// A turn runs, on the settings that went with it when it is one of ours.
    pub(crate) fn turn_started(&mut self, is_ours: bool) {
        let turn = self.turn.get_or_insert_default();
        if is_ours && turn.run.is_none() {
            let sent = self.sent.take();
            turn.run = Some(sent.unwrap_or_else(|| self.run.clone()));
        }
    }

    /// No turn runs any more: what was chosen meanwhile is what the next message runs on.
    pub(crate) fn turn_ended(&mut self) {
        self.turn = None;
        // Another list may have come since whoever asked was told that the switch waits.
        if self.rule_out() {
            self.wanted.note_late_failure();
        }
        self.bring_in();
    }

    /// `model/rerouted` during a turn.
    pub(crate) fn on_rerouted(&mut self, params: &Value) {
        let model = text(params, "toModel").filter(|model| !model.is_empty());
        if let (Some(turn), Some(model)) = (&mut self.turn, model) {
            turn.rerouted = Some(model.to_owned());
        }
    }

    /// What the account's Codex offers now, whole. What was chosen stays, listed or not.
    pub(crate) fn offer(&mut self, models: Vec<ModelChoice>) {
        self.offered = Offered::new(models);
    }

    pub(crate) fn set_mode(&mut self, mode: PermissionModeId) -> Result<(), CommandRefused> {
        if !modes::OFFERED.contains(&mode) {
            return Err(CommandRefused::NotOffered);
        }
        self.run.mode.choose(Some(mode));
        Ok(())
    }

    /// The mode from before a [`Self::set_mode`] that came to nothing.
    pub(crate) fn go_back_to(&mut self, mode: Option<PermissionModeId>) {
        self.run.mode.choose(mode);
    }

    pub(crate) fn set_model(&mut self, model: &str) -> Result<(), CommandRefused> {
        if model.is_empty() || !self.offered.may_have(model) {
            return Err(CommandRefused::NotOffered);
        }
        self.wanted.settle_waiting(&SwitchStanding::Overridden);
        self.run.choose_model(model, &self.offered);
        Ok(())
    }

    pub(crate) fn set_effort(&mut self, level: &str) -> Result<(), CommandRefused> {
        let is_taken = |model: &str| self.offered.takes(model, level);
        if level.is_empty() || !self.run.model().is_none_or(is_taken) {
            return Err(CommandRefused::NotOffered);
        }
        self.wanted.settle_waiting(&SwitchStanding::Overridden);
        self.run.effort.choose(Some(level.to_owned()));
        Ok(())
    }

    pub(crate) fn view(&self) -> ChatControls {
        let next = self.next();
        let turn = self.turn.as_ref();
        let now = turn.and_then(|turn| turn.run.as_ref()).unwrap_or(&next);
        let model = now.model().map(|model| self.offered.official(model));
        let rerouted = turn.and_then(|turn| turn.rerouted.as_deref());
        let picked = now
            .model()
            .filter(|_| now.model.is_chosen && rerouted.is_none());
        let efforts = next.model().and_then(|model| self.offered.efforts(model));
        ChatControls {
            mode: now.mode.value,
            modes: modes::OFFERED.to_vec(),
            model: rerouted.or(model).map(str::to_owned),
            models: self.offered.models().to_vec(),
            effort: now.effort().map(str::to_owned),
            efforts: efforts.unwrap_or_default().to_vec(),
            switching: turn.and_then(|turn| self.switching(turn, &next)),
            picked_model: picked.map(str::to_owned),
            model_options: Vec::new(),
        }
    }

    /// What of `next` the turn that runs does not run on; nothing is said of somebody else's.
    fn switching(&self, turn: &Turn, next: &Run) -> Option<Switching> {
        let now = turn.run.as_ref()?;
        let runs_on = |model: &str| {
            let is_moved_there = turn.rerouted.as_deref() == Some(self.offered.official(model));
            is_moved_there || now.is_on(model, &self.offered)
        };
        let is_at = |level: &str| now.effort() == Some(level);
        let switching = Switching {
            mode: next
                .mode
                .value
                .filter(|_| next.mode.value != now.mode.value),
            model: next
                .model()
                .filter(|model| !runs_on(model))
                .map(str::to_owned),
            effort: next
                .effort()
                .filter(|level| !is_at(level))
                .map(str::to_owned),
        };
        (switching != Switching::default()).then_some(switching)
    }

    /// The settings of `thread/start`, `thread/resume` and `thread/fork`: `approvalPolicy`,
    /// `approvalsReviewer`, `sandbox` and, when one was chosen, `model`.
    pub(crate) fn thread_settings(&self) -> Map<String, Value> {
        let mut settings = modes::thread_settings(self.run.mode.value);
        let chosen = self.run.model().filter(|_| self.run.model.is_chosen);
        if let Some(model) = chosen {
            settings.insert("model".to_owned(), json!(self.offered.official(model)));
        }
        settings
    }

    /// The settings of `turn/start`: `approvalPolicy`, `approvalsReviewer`, `sandboxPolicy` and,
    /// when known, `model` and `effort`; to plan, or to do so no longer, `collaborationMode`; the
    /// speed where one was chosen, as `serviceTier`. The turn that comes of it runs on them,
    /// whatever is chosen before it begins.
    pub(crate) fn turn_settings(&mut self) -> Map<String, Value> {
        let mut run = self.next();
        let mode = *run.mode.value.get_or_insert(PermissionModeId::Default);
        let mut settings = modes::turn_settings(mode);
        if let Some(model) = run.model() {
            let model = self.offered.official(model);
            settings.insert("model".to_owned(), json!(model));
            // A copy of a conversation that plans does not: it is told every time.
            self.is_planning |= mode == PermissionModeId::Plan;
            if self.is_planning {
                let way = modes::way_of_working(mode, model, run.effort());
                settings.insert("collaborationMode".to_owned(), way);
            }
        }
        if let Some(effort) = run.effort() {
            settings.insert("effort".to_owned(), json!(effort));
        }
        if run.tier.is_chosen {
            let tier = self.offered.tier_of(&run).unwrap_or(STANDARD_TIER);
            settings.insert("serviceTier".to_owned(), json!(tier));
        }
        self.sent = Some(run);
        settings
    }

    /// `SwitchWhenIdle`.
    pub(crate) fn want(&mut self, wanted: WantedSwitch) {
        self.wanted.ask(wanted);
        self.rule_out();
        self.note_already();
        if self.turn.is_none() {
            self.bring_in();
        }
    }

    pub(crate) fn own_choice(&self) -> WantedSwitch {
        let own = self.run.model();
        let row = own.and_then(|model| self.offered.row(model));
        let model = row.map(|row| row.id.as_str()).or(own);
        let is_taken = |level: &&str| model.is_none_or(|model| self.offered.takes(model, level));
        WantedSwitch {
            model: model.map(str::to_owned),
            effort: self.run.effort().filter(is_taken).map(str::to_owned),
            is_from_menu: row.is_some(),
        }
    }

    pub(crate) fn differs_from(&self, wanted: &WantedSwitch) -> bool {
        let next = self.next();
        let is_other_model = |model: &str| {
            let own = next.model();
            own.is_some_and(|own| !self.offered.is_same(own, model))
        };
        let is_other_effort = |level: &str| next.effort().is_some_and(|own| own != level);
        wanted.model.as_deref().is_some_and(is_other_model)
            || wanted.effort.as_deref().is_some_and(is_other_effort)
    }

    pub(crate) fn switch_report(&self) -> Option<&SwitchReport> {
        self.wanted.report()
    }

    pub(crate) fn unmet_switch(&self) -> Option<&SwitchReport> {
        let next = self.next();
        self.wanted.unmet(
            |model| next.is_on(model, &self.offered),
            |level| next.effort() == Some(level),
        )
    }

    pub(crate) fn take_failed_switch(&mut self) -> Option<SwitchReport> {
        self.wanted.take_late_failure()
    }

    /// What the next message goes with: a switch that waits for the turn's end is in force then.
    fn next(&self) -> Run {
        let mut next = self.run.clone();
        if let Some(model) = self.wanted.model() {
            next.choose_model(model, &self.offered);
        }
        if let Some(level) = self.wanted.effort() {
            next.effort.choose(Some(level.to_owned()));
        }
        next
    }

    /// What waited is what the next message goes with.
    fn bring_in(&mut self) {
        self.run = self.next();
        self.wanted.settle_waiting(&SwitchStanding::Done);
    }

    /// Turns down what of a switch that waits the list rules out; whether there was any.
    fn rule_out(&mut self) -> bool {
        let is_missing = self
            .wanted
            .listed_model()
            .is_some_and(|model| !self.offered.may_have(model));
        if is_missing {
            self.wanted.settle_model(SwitchStanding::NotOffered);
        }
        let model = self.wanted.model().or(self.run.model());
        let is_untaken = model
            .zip(self.wanted.effort())
            .is_some_and(|(model, level)| !self.offered.takes(model, level));
        if is_untaken {
            self.wanted.settle_effort(SwitchStanding::NotOffered);
        }
        is_missing || is_untaken
    }

    /// Settles what is so already, in the turn that runs too.
    fn note_already(&mut self) {
        let turn = self.turn.as_ref().and_then(|turn| turn.run.as_ref());
        let now = turn.unwrap_or(&self.run);
        let runs = [&self.run, now];
        let is_on = |model: &str| runs.iter().all(|run| run.is_on(model, &self.offered));
        let is_at = |level: &str| runs.iter().all(|run| run.effort() == Some(level));
        let is_model_so = self.wanted.model().is_some_and(is_on);
        let is_effort_so = self.wanted.effort().is_some_and(is_at);
        if is_model_so {
            self.wanted.settle_model(SwitchStanding::Already);
        }
        // One for a model that is yet to come goes with it.
        if is_effort_so && self.wanted.model().is_none() {
            self.wanted.settle_effort(SwitchStanding::Already);
        }
    }
}
