//! Who verifies a task, settled as it starts: the card `start{verify}` names, else the project's
//! default verifier; nobody for a review, a task without a branch of its own, or `verify: false`.

use cm_proto::{ApiError, CrewMember, CrewVerifyChoice, CrewVerifySkip, CrewWorkspace};
use serde::Deserialize;

use super::Verify;
use crate::crew::board::Task;
use crate::crew::directory::validate::invalid;
use crate::crew::{Crew, State};

/// `start`'s `verify`: a card's name or id, `false` for nobody, `true` for the project's default.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(untagged)]
pub(in crate::crew) enum VerifyArg {
    On(bool),
    Card(String),
}

impl Crew {
    /// Of a task drafted for `start`; refused when the card named is no verifier of the project.
    pub(in crate::crew) fn verifier_for(
        &self,
        task: &Task,
        wanted: Option<&VerifyArg>,
        is_review: bool,
    ) -> Result<Verify, ApiError> {
        let state = self.state();
        let named = match wanted {
            Some(VerifyArg::Card(name)) => Some(named_card(&state, task, name)?),
            _ => None,
        };
        if is_review {
            return Ok(Verify::skipped(CrewVerifySkip::Review));
        }
        if task.workspace == CrewWorkspace::Goal {
            return Ok(Verify::skipped(CrewVerifySkip::NoBranch));
        }
        if wanted == Some(&VerifyArg::On(false)) {
            return Ok(Verify::skipped(CrewVerifySkip::Declined));
        }
        let (card, chosen) = match named {
            Some(card) => (card, CrewVerifyChoice::Named),
            None => match default_card(&state, task) {
                Some(card) => (card, CrewVerifyChoice::Default),
                None => return Ok(Verify::skipped(CrewVerifySkip::NoVerifier)),
            },
        };
        let author = state.family(&task.worker, task.model.as_deref());
        let verifier = state.family(&card.worker, card.model.as_deref());
        let is_same_family = author.is_some() && author == verifier;
        Ok(Verify::by(&card, chosen, is_same_family))
    }
}

fn named_card(state: &State, task: &Task, name: &str) -> Result<CrewMember, ApiError> {
    let project = state
        .project(&task.project)
        .ok_or_else(|| crate::crew::directory::project_not_found(&task.project))?;
    let verifiers = || {
        let names: Vec<&str> = project
            .view
            .members
            .iter()
            .filter(|member| member.is_verifier && !member.is_lead)
            .map(|member| member.name.as_str())
            .collect();
        match names.is_empty() {
            true => "the project has no verifier: mark a card as one in the lineup".to_owned(),
            false => format!("its verifiers are: {}", names.join(", ")),
        }
    };
    let shown = crate::team::stream::clean(name, 40);
    let Some(card) = project.member_named(name.trim()) else {
        return Err(invalid(
            "verify",
            "unknown_member",
            format!("the project has no member {shown}; {}", verifiers()),
        ));
    };
    if card.is_lead {
        return Err(invalid(
            "verify",
            "lead",
            format!("{} is a pilot; {}", card.name, verifiers()),
        ));
    }
    if !card.is_verifier {
        return Err(invalid(
            "verify",
            "not_verifier",
            format!("{} is not marked as a verifier; {}", card.name, verifiers()),
        ));
    }
    Ok(card.clone())
}

/// The project's default verifier, while it is still one.
fn default_card(state: &State, task: &Task) -> Option<CrewMember> {
    let project = state.project(&task.project)?;
    let id = project.view.default_verifier.as_deref()?;
    project
        .view
        .members
        .iter()
        .find(|member| member.id == id && member.is_verifier && !member.is_lead)
        .cloned()
}
