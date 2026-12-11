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
    /// Of a task drafted for `start`; refused when the card named is no verifier of the project,
    /// or the task's own card.
    pub(in crate::crew) fn verifier_for(
        &self,
        task: &Task,
        wanted: Option<&VerifyArg>,
        is_review: bool,
    ) -> Result<Verify, ApiError> {
        if is_review {
            return Ok(Verify::skipped(CrewVerifySkip::Review));
        }
        if task.workspace == CrewWorkspace::Goal {
            return Ok(Verify::skipped(CrewVerifySkip::NoBranch));
        }
        if wanted == Some(&VerifyArg::On(false)) {
            return Ok(Verify::skipped(CrewVerifySkip::Declined));
        }
        let state = self.state();
        let (card, chosen) = match wanted {
            Some(VerifyArg::Card(name)) => {
                (named_card(&state, task, name)?, CrewVerifyChoice::Named)
            }
            // Nobody checks their own work: the default verifier's own tasks go unverified.
            _ => match default_card(&state, task).filter(|card| !is_own(task, card)) {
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

impl Crew {
    /// A fork's, which is new work with a branch of its own: chosen as its original's was, else
    /// as any task's is.
    pub(in crate::crew) fn verifier_of_fork(
        &self,
        fork: &Task,
        original: Option<&Verify>,
    ) -> Option<Verify> {
        let original = original?;
        let wanted = match (original.chosen, original.skip) {
            (Some(CrewVerifyChoice::Named), _) => original.member.clone().map(VerifyArg::Card),
            (_, Some(CrewVerifySkip::Declined)) => Some(VerifyArg::On(false)),
            _ => None,
        };
        self.verifier_for(fork, wanted.as_ref(), false)
            .or_else(|_| self.verifier_for(fork, None, false))
            .ok()
    }

    /// Its verification moved to another verifier card.
    pub(in crate::crew) async fn verifier_moved(&self, author: &str, card: &str, name: &str) {
        let is_same_family = {
            let state = self.state();
            let task = state.tasks.get(author);
            let member = task
                .and_then(|task| state.project(&task.project))
                .and_then(|project| project.member(card));
            match (task, member) {
                (Some(task), Some(member)) => {
                    let of_author = state.family(&task.worker, task.model.as_deref());
                    let of_card = state.family(&member.worker, member.model.as_deref());
                    of_author.is_some() && of_author == of_card
                }
                _ => false,
            }
        };
        self.set_verify(author, |verify| {
            verify.member = Some(card.to_owned());
            verify.member_name = Some(name.to_owned());
            verify.is_same_family = is_same_family;
        })
        .await;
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
    if is_own(task, card) {
        return Err(invalid(
            "verify",
            "own_card",
            format!(
                "{} does the task itself; name another verifier: {}",
                card.name,
                verifiers()
            ),
        ));
    }
    Ok(card.clone())
}

/// The card is the task's own.
fn is_own(task: &Task, card: &CrewMember) -> bool {
    task.member.as_deref() == Some(card.id.as_str())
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
