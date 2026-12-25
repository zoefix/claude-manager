//! Which family of models a card works with, as far as a verifier goes: one of another family
//! catches more of what the author's missed.

use cm_proto::{HostAgentKind, TeamMemberRef};

use crate::crew::State;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Family {
    Claude,
    Gpt,
    Gemini,
}

impl State {
    /// `None` when nothing says: a program of the person's own, say.
    pub(super) fn family(&self, worker: &TeamMemberRef, model: Option<&str>) -> Option<Family> {
        if let Some(family) = named(model).and_then(of_model) {
            return Some(family);
        }
        let agent = match worker {
            TeamMemberRef::Account(_) => return Some(Family::Claude),
            TeamMemberRef::Codex(_) => return Some(Family::Gpt),
            TeamMemberRef::Agent(agent) => agent,
            TeamMemberRef::Unknown => return None,
        };
        let reading = self.agents.get(agent)?;
        let listed = reading.models.iter().find(|model| model.is_default);
        let own = named(reading.model.as_deref()).or(listed.map(|model| model.id.as_str()));
        if let Some(family) = own.and_then(of_model) {
            return Some(family);
        }
        match reading.kind? {
            HostAgentKind::ClaudeCode => Some(Family::Claude),
            HostAgentKind::Codex => Some(Family::Gpt),
            HostAgentKind::Gemini | HostAgentKind::Antigravity => Some(Family::Gemini),
            HostAgentKind::Custom | HostAgentKind::Cli => None,
        }
    }
}

fn named(model: Option<&str>) -> Option<&str> {
    model.filter(|model| !model.trim().is_empty())
}

/// The family a model's name says.
fn of_model(model: &str) -> Option<Family> {
    let model = model.trim().to_ascii_lowercase();
    let has = |part: &str| model.contains(part);
    if has("claude") || has("opus") || has("sonnet") || has("haiku") {
        return Some(Family::Claude);
    }
    if has("gemini") {
        return Some(Family::Gemini);
    }
    let is_o_series = ["o1", "o3", "o4"]
        .iter()
        .any(|prefix| model.starts_with(prefix));
    if has("gpt") || has("codex") || is_o_series {
        return Some(Family::Gpt);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_models_name_says_its_family() {
        assert_eq!(of_model("claude-opus-4-1"), Some(Family::Claude));
        assert_eq!(of_model("Sonnet"), Some(Family::Claude));
        assert_eq!(of_model("gpt-5-codex"), Some(Family::Gpt));
        assert_eq!(of_model("o3"), Some(Family::Gpt));
        assert_eq!(of_model("gemini-2.5-pro"), Some(Family::Gemini));
        assert_eq!(of_model("llama-3"), None);
    }

    #[test]
    fn an_accounts_two_workers_are_of_two_families() {
        let state = State::default();
        let account = cm_model::InstanceId::generate();
        let of = |worker: TeamMemberRef| state.family(&worker, None);
        assert_eq!(of(TeamMemberRef::Account(account)), Some(Family::Claude));
        assert_eq!(of(TeamMemberRef::Codex(account)), Some(Family::Gpt));
    }
}
