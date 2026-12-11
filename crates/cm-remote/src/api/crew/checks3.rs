//! How the computer reads the requests about 協作 its third phone version added or changed:
//! strictly, as every other, and what is `crew3`'s only from a session `computer.get` gave
//! [`PhoneFeature::Crew3`]. Older sessions read the rest as before.

use super::checks::{note, plain};
use super::validate::{bytes, check, goal, key, project, project_update, task, tasks_query};
use super::{
    ApproveCrewCommand, CrewDashboardQuery, CrewDecisionsQuery, CrewTasksQuery, GetCrewFlow,
    GetCrewHandover, UpdateCrewProject,
};
use crate::api::codec::{DecodeError, PhoneRequest, parse};
use crate::api::computer::PhoneFeature;
use crate::api::error::ApiError;
use crate::api::granted::Granted;
use crate::api::limits::{
    MAX_CREW_DECISION_QUERY_CHARS, MAX_CREW_LEAD_WATCHES, MAX_CREW_LINE_BYTES, MAX_CREW_OPEN_GOALS,
    MIN_CREW_LEAD_WATCHES,
};

/// What `unsupported` names for a session not given `crew3`.
const CREW3: &str = "crew3";

fn require_crew3(granted: &Granted) -> Result<(), ApiError> {
    if granted.has_feature(PhoneFeature::Crew3) {
        Ok(())
    } else {
        Err(ApiError::unsupported(CREW3))
    }
}

/// `what` holds only with `crew3`.
fn crew3_only(is_asked: bool, granted: &Granted) -> Result<(), ApiError> {
    if is_asked {
        require_crew3(granted)
    } else {
        Ok(())
    }
}

impl PhoneRequest for CrewTasksQuery {
    fn parse(body: &[u8]) -> Result<Self, DecodeError> {
        Self::parse_granted(body, &Granted::none())
    }

    fn parse_granted(body: &[u8], granted: &Granted) -> Result<Self, DecodeError> {
        let query: Self = parse(body)?;
        tasks_query(&query)?;
        if let Some(result) = query.result {
            require_crew3(granted)?;
            check(result != super::CrewTaskResult::Unknown, "result")?;
        }
        Ok(query)
    }
}

impl PhoneRequest for UpdateCrewProject {
    fn parse(body: &[u8]) -> Result<Self, DecodeError> {
        Self::parse_granted(body, &Granted::none())
    }

    fn parse_granted(body: &[u8], granted: &Granted) -> Result<Self, DecodeError> {
        let update: Self = parse(body)?;
        project_update(&update)?;
        crew3_only(
            update.leads_open_goals.is_some()
                || update.max_open_goals.is_some()
                || update.max_watches.is_some(),
            granted,
        )?;
        check(
            update
                .max_open_goals
                .is_none_or(|most| (1..=MAX_CREW_OPEN_GOALS).contains(&most)),
            "maxOpenGoals",
        )?;
        check(
            update
                .max_watches
                .is_none_or(|most| (MIN_CREW_LEAD_WATCHES..=MAX_CREW_LEAD_WATCHES).contains(&most)),
            "maxWatches",
        )?;
        Ok(update)
    }
}

/// Approving for good is approving: refusing a command with it is refused, so that it is never
/// read as anything else.
impl PhoneRequest for ApproveCrewCommand {
    fn parse(body: &[u8]) -> Result<Self, DecodeError> {
        Self::parse_granted(body, &Granted::none())
    }

    fn parse_granted(body: &[u8], granted: &Granted) -> Result<Self, DecodeError> {
        let approve: Self = parse(body)?;
        task(&approve.task)?;
        key("question", &approve.question)?;
        note("note", approve.note.as_deref())?;
        crew3_only(approve.always, granted)?;
        check(!approve.always || approve.approve, "always")?;
        Ok(approve)
    }
}

impl PhoneRequest for GetCrewHandover {
    fn parse(body: &[u8]) -> Result<Self, DecodeError> {
        Self::parse_granted(body, &Granted::none())
    }

    fn parse_granted(body: &[u8], granted: &Granted) -> Result<Self, DecodeError> {
        let get: Self = parse(body)?;
        goal(&get.goal)?;
        require_crew3(granted)?;
        Ok(get)
    }
}

impl PhoneRequest for GetCrewFlow {
    fn parse(body: &[u8]) -> Result<Self, DecodeError> {
        Self::parse_granted(body, &Granted::none())
    }

    fn parse_granted(body: &[u8], granted: &Granted) -> Result<Self, DecodeError> {
        let get: Self = parse(body)?;
        goal(&get.goal)?;
        require_crew3(granted)?;
        Ok(get)
    }
}

impl PhoneRequest for CrewDashboardQuery {
    fn parse(body: &[u8]) -> Result<Self, DecodeError> {
        Self::parse_granted(body, &Granted::none())
    }

    fn parse_granted(body: &[u8], granted: &Granted) -> Result<Self, DecodeError> {
        let query: Self = parse(body)?;
        project(&query.project)?;
        require_crew3(granted)?;
        Ok(query)
    }
}

impl PhoneRequest for CrewDecisionsQuery {
    fn parse(body: &[u8]) -> Result<Self, DecodeError> {
        Self::parse_granted(body, &Granted::none())
    }

    fn parse_granted(body: &[u8], granted: &Granted) -> Result<Self, DecodeError> {
        let query: Self = parse(body)?;
        project(&query.project)?;
        query.goal.as_deref().map_or(Ok(()), goal)?;
        if let Some(text) = &query.text {
            if text.chars().count() > MAX_CREW_DECISION_QUERY_CHARS {
                return Err(ApiError::too_large("text", MAX_CREW_DECISION_QUERY_CHARS).into());
            }
            plain("text", text)?;
            check(!text.contains(['\n', '\t']), "text")?;
        }
        // The computer's own cursor: one line of its, not a key.
        if let Some(after) = &query.after {
            bytes("after", after, MAX_CREW_LINE_BYTES)?;
            check(!after.is_empty(), "after")?;
            plain("after", after)?;
            check(!after.contains(['\n', '\t']), "after")?;
        }
        require_crew3(granted)?;
        Ok(query)
    }
}
