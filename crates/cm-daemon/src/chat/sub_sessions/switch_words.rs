//! How a switch of a sub-session's model and effort came out, as Claude is told it and as the
//! app's own answer gives it; and how models are named to Claude and by it. The app reads Claude's
//! line of each sub-session back into a sentence of its own, so this, the plugin and the app are
//! held to the same lines (`tests/fixtures/sub_session_switch.json`).

use cm_chat::conversation::{SwitchPart, SwitchReport, SwitchStanding};
use cm_chat_proto::ModelChoice;
use cm_model::Provider;
use cm_proto::{
    SubSessionSwitch, SubSessionSwitchOutcome as Outcome, SubSessionSwitchReason as Reason,
    claude_model_name,
};

use super::model::SessionStatus;
use crate::chat::runners::RunsWith;

/// The plugin passes on no more of a refusal.
const MAX_DENIAL_CHARS: usize = 300;
const MAX_NAMED_CHARS: usize = 40;

pub(super) const NOT_OPEN: &str = "not open";
pub(super) const NOTHING_NAMED: &str = "Not switched: name a model, an effort or both, and the \
     sub-sessions by the ids start_session and list_sessions give, or leave them out for all \
     that are open.";
pub(super) const NOT_ASKED: &str = "Not switched: the person did not ask for it in the message \
     this turn began with. Ask them first, and call this again once they say so in a message of \
     their own.";
pub(super) const NONE_OPEN: &str = "Not switched: this conversation has no open sub-sessions. One \
     that is closed goes on with the model it had; the person can switch it once it is open again.";

pub(super) const NONE_OF_ITS_OWN: &str = "Not switched: the open sub-sessions of this \
     conversation are with another agent, which has models of its own. The person can switch one \
     in that conversation itself.";

/// A sub-session with another agent than the conversation that asks: the menu is not its own.
pub(super) fn of_another(agent: Provider) -> String {
    format!(
        "not switched: it is with {}, which has models of its own; the person can switch it there",
        agent.name()
    )
}

/// `opus` and `opus[1m]` name the same model: the brackets ask for its long context.
fn plain(name: &str) -> String {
    let name = name.split('[').next().unwrap_or_default();
    name.to_ascii_lowercase()
}

fn row_of<'a>(model: &str, menu: &'a [ModelChoice]) -> Option<&'a ModelChoice> {
    let name = plain(model);
    let is_it = |full: &String| plain(full) == name;
    menu.iter()
        .find(|row| plain(&row.id) == name || row.model.as_ref().is_some_and(is_it))
}

/// What a person calls `model`, which may be an alias that `menu` explains.
pub(super) fn name_of(model: &str, menu: &[ModelChoice]) -> String {
    let row = row_of(model, menu);
    let full = row.and_then(|row| row.model.as_deref()).unwrap_or(model);
    let name = claude_model_name(full)
        .or_else(|| row.map(|row| row.label.clone()))
        .unwrap_or_else(|| model.to_owned());
    match model.split_once('[') {
        Some((_, context)) => {
            let context = context.trim_end_matches(']').to_ascii_uppercase();
            format!("{name} ({context} context)")
        }
        None => name,
    }
}

/// The model Claude named, as `/model` takes it, and whether the conversation's menu lists it: by
/// its id there, its full name or what a person calls it; else the one the conversation itself
/// runs on.
pub(super) fn find_model(asked: &str, own: &RunsWith) -> Option<(String, bool)> {
    let is_it = |name: &str| name.eq_ignore_ascii_case(asked);
    let is_named = |row: &&ModelChoice| {
        let full = row.model.as_deref().unwrap_or(&row.id);
        is_it(&row.id)
            || is_it(&row.label)
            || is_it(full)
            || claude_model_name(full).is_some_and(|name| is_it(&name))
    };
    let controls = &own.controls;
    if let Some(row) = controls.models.iter().find(is_named) {
        return Some((row.id.clone(), true));
    }
    let runs_on = [&own.own.model, &controls.model, &controls.picked_model];
    let mut runs_on = runs_on.into_iter().flatten();
    let model = runs_on.find(|name| is_it(name))?;
    let is_listed = row_of(model, &controls.models).is_some();
    Some((model.clone(), is_listed))
}

pub(super) fn no_such_model(asked: &str, menu: &[ModelChoice]) -> String {
    const REST: &str = " and more, which list_sessions names.";
    let asked: String = asked.chars().take(MAX_NAMED_CHARS).collect();
    let mut words = format!("Not switched: the model menu here has no \"{asked}\"");
    if menu.is_empty() {
        words.push_str(", and it has not said yet which models it has.");
        return words;
    }
    words.push_str(". It has");
    for (at, row) in menu.iter().enumerate() {
        let comma = if at == 0 { "" } else { "," };
        let next = format!("{comma} \"{}\" ({})", row.id, name_of(&row.id, menu));
        if words.chars().count() + next.chars().count() + REST.len() > MAX_DENIAL_CHARS {
            words.push_str(REST);
            return words;
        }
        words.push_str(&next);
    }
    words.push('.');
    words
}

/// The efforts the menu's models take, lowest first.
fn efforts_of(own: &RunsWith) -> Vec<&str> {
    let listed = own.controls.models.iter().flat_map(|row| &row.efforts);
    let mut efforts: Vec<&str> = Vec::new();
    for effort in listed.chain([&own.controls.efforts]).flatten() {
        if !efforts.contains(&effort.as_str()) {
            efforts.push(effort);
        }
    }
    efforts
}

/// The effort Claude named, by the CLI's own word for it: `xhigh` reads Extra in the app's menu.
pub(super) fn find_effort(asked: &str, own: &RunsWith) -> Result<String, String> {
    let word = asked.to_ascii_lowercase();
    let word = if word == "extra" { "xhigh" } else { &word };
    let efforts = efforts_of(own);
    let is_known = efforts.is_empty() || efforts.contains(&word);
    if cm_proto::is_effort_word(word) && is_known {
        return Ok(word.to_owned());
    }
    let asked: String = asked.chars().take(MAX_NAMED_CHARS).collect();
    let mut words = format!("Not switched: \"{asked}\" is no effort");
    if !efforts.is_empty() {
        words.push_str(" the models here take. They take ");
        words.push_str(&efforts.join(", "));
    }
    words.push('.');
    Err(words)
}

/// How one part came out; `is_model` for the model, else the effort.
fn part_words(part: &SwitchPart, is_model: bool) -> String {
    let words = match &part.standing {
        SwitchStanding::Waiting | SwitchStanding::Asked => "waits",
        SwitchStanding::Done => "switched",
        SwitchStanding::Already => "already so",
        SwitchStanding::NoFast => "not switched, fast mode is on there and this model has none",
        SwitchStanding::NotOffered if is_model => "not switched, its model menu does not have it",
        SwitchStanding::NotOffered => "not switched, this model does not take it",
        SwitchStanding::Refused { reason: Some(said) } => {
            let said = said.split_whitespace().collect::<Vec<_>>().join(" ");
            return format!("not switched, Claude Code said \"{said}\"");
        }
        SwitchStanding::Refused { reason: None } => "not switched, Claude Code turned it down",
        SwitchStanding::Unanswered => "not known, Claude Code did not answer in time",
        SwitchStanding::Overridden => "not switched, something else was chosen there meanwhile",
        SwitchStanding::LeftOut => "not switched, as the model was not",
    };
    words.to_owned()
}

/// How the switch came out, the model and the effort each; what the sub-session does goes first
/// where that is what a part waits for.
pub(super) fn said(
    report: &SwitchReport,
    status: Option<SessionStatus>,
    menu: &[ModelChoice],
) -> String {
    let mut parts = Vec::new();
    if let Some(status) = status.filter(|status| report.is_open() && status.is_busy()) {
        parts.push(status.words().to_owned());
    }
    if let Some(model) = &report.model {
        let name = name_of(&model.value, menu);
        parts.push(format!("model {name}: {}", part_words(model, true)));
    }
    if let Some(effort) = &report.effort {
        let level = &effort.value;
        parts.push(format!("effort {level}: {}", part_words(effort, false)));
    }
    parts.join("; ")
}

fn reason_of(standing: &SwitchStanding, is_model: bool) -> Reason {
    match standing {
        SwitchStanding::NoFast => Reason::NoFast,
        SwitchStanding::NotOffered if is_model => Reason::ModelNotOffered,
        SwitchStanding::NotOffered => Reason::EffortNotOffered,
        SwitchStanding::Refused { .. } => Reason::Refused,
        SwitchStanding::Unanswered => Reason::Unanswered,
        SwitchStanding::Overridden => Reason::Overridden,
        _ => Reason::Unknown,
    }
}

/// The same for the app's own answer; no report is a sub-session that is not open.
pub(super) fn outcome_of(
    session: String,
    title: String,
    report: Option<&SwitchReport>,
) -> SubSessionSwitch {
    let not_in_force = |part: &'_ Option<SwitchPart>| {
        let standing = part.as_ref().map(|part| part.standing.clone());
        standing.filter(|standing| !standing.is_in_force())
    };
    let (mut reason, mut said) = (None, None);
    let outcome = match report {
        None => Outcome::Closed,
        Some(report) if report.is_open() => Outcome::Waiting,
        Some(report) => {
            let model = not_in_force(&report.model);
            let is_model = model.is_some();
            match model.or_else(|| not_in_force(&report.effort)) {
                Some(standing) => {
                    reason = Some(reason_of(&standing, is_model));
                    if let SwitchStanding::Refused { reason } = standing {
                        said = reason;
                    }
                    if is_model || report.model.is_none() {
                        Outcome::Failed
                    } else {
                        Outcome::ModelOnly
                    }
                }
                None if report.parts().all(is_as_before) => Outcome::Already,
                None => Outcome::Switched,
            }
        }
    };
    SubSessionSwitch {
        session,
        title,
        outcome,
        reason,
        said,
    }
}

fn is_as_before(part: &SwitchPart) -> bool {
    part.standing == SwitchStanding::Already
}

#[cfg(test)]
#[path = "switch_words_tests.rs"]
mod tests;
