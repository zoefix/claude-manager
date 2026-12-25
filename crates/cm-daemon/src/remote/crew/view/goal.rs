use std::time::Duration;

use cm_chat_proto::ChatRef;
use cm_proto::{
    CrewGoalState, CrewGoalWaitReason, CrewGoalWaitWhy, CrewLandingProblem, CrewLandingState,
    CrewRuleState, TeamMemberRef,
};
use cm_remote::api as phone;
use cm_remote::api::limits::{CREW_LINE_BYTES, MAX_CREW_ASKS};
use jiff::Timestamp;

use super::{View, account, name_of, words};
use crate::remote::push::crew::RECORDS_AFTER;

/// Messages waiting for a lead, and lead changes, a phone is shown.
const MAX_LISTED: usize = 20;

impl View {
    pub(crate) fn goal(&self, goal: &cm_proto::CrewGoal) -> phone::CrewGoal {
        let need = need_of(goal);
        let (chat, is_chat_live) = self.goal_chat(goal);
        let cm_proto::CrewGoal {
            id,
            project,
            title,
            folder,
            state,
            waiting,
            session: _,
            lead,
            delay,
            goes_on_at: _,
            waiting_messages,
            news_waits,
            chat: _,
            host: _,
            menu_since,
            lead_changes,
            branch,
            work_branch: _,
            landing,
            counts,
            is_archived,
            created_at,
            updated_at,
            asks,
            card_since,
            record,
            rules,
        } = goal;
        // A rule waiting for the person is decided at the computer only: no phone lists it.
        let rules_asked = rules
            .iter()
            .filter(|rule| rule.state == CrewRuleState::Proposed)
            .count();
        let places = self.places_of_goal(project, folder);
        let cm_proto::CrewCounts {
            needs_you,
            working,
            waiting: waiting_tasks,
            for_lead,
            closed,
            landed,
            unlanded,
            unmerged,
        } = *counts;
        self.shown(phone::CrewGoal {
            id: id.clone(),
            project: project.clone(),
            title: places.line(title, CREW_LINE_BYTES),
            folder: self.folder(folder),
            state: words::goal_state(*state),
            waiting: waiting.as_ref().map(|waiting| phone::CrewGoalWaiting {
                reason: words::goal_wait(waiting.reason),
                worker: waiting.worker.as_ref().map(|named| self.worker_name(named)),
                until: waiting.until,
                detail: waiting
                    .detail
                    .as_deref()
                    .map(|detail| places.plain(detail, CREW_LINE_BYTES)),
                why: waiting.why.map(words::goal_wait_why),
                short: waiting.short.map(words::shortage),
                wider: waiting.wider.as_ref().map(|wider| self.wider(wider)),
            }),
            need,
            lead: lead.as_ref().map(|named| self.worker_name(named)),
            delay: delay.as_ref().map(|delay| phone::CrewGoalDelay {
                reason: words::goal_delay(delay.reason),
                since: delay.since,
                worker: delay.worker.as_ref().map(|named| self.worker_name(named)),
                cause: delay.cause.map(words::handover),
                actual_cause: delay.cause.map(words::handover_as_is),
            }),
            waiting_messages: waiting_messages
                .iter()
                .take(MAX_LISTED)
                .map(|message| phone::CrewWaitingMessage {
                    key: message.key.clone(),
                    text: places.line(&message.text, CREW_LINE_BYTES),
                    images: message.images,
                    at: message.at,
                })
                .collect(),
            news_waits: *news_waits,
            chat,
            is_chat_live,
            menu_since: *menu_since,
            lead_changes: lead_changes
                .iter()
                .rev()
                .take(MAX_LISTED)
                .rev()
                .map(|change| phone::CrewLeadChange {
                    from: change.from.as_ref().map(|named| self.worker_name(named)),
                    to: self.worker_name(&change.to),
                    cause: change.cause.map(words::handover),
                    actual_cause: change.cause.map(words::handover_as_is),
                    context_lost: change.context_lost,
                    at: change.at,
                })
                .collect(),
            branch: branch.as_deref().map(name_of),
            landing: landing.as_ref().map(|landing| self.landing(landing)),
            counts: phone::CrewCounts {
                needs_you: needs_you.saturating_sub(u32::try_from(rules_asked).unwrap_or(u32::MAX)),
                working,
                waiting: waiting_tasks,
                for_lead,
                closed,
                landed: Some(landed),
                unlanded: Some(unlanded),
                unmerged: Some(unmerged),
            },
            is_archived: *is_archived,
            created_at: *created_at,
            updated_at: *updated_at,
            asks: asks
                .iter()
                .take(MAX_CREW_ASKS)
                .map(|ask| self.ask(ask, &places))
                .collect(),
            card_since: *card_since,
            record: record.map(|record| phone::CrewRecordSize {
                bytes: record.bytes,
                limit: record.limit,
            }),
        })
    }

    /// Its 駕駛員's conversation: the running one, else the last one's record, under the account
    /// that ran it last. None of an account that went with its records.
    fn goal_chat(&self, goal: &cm_proto::CrewGoal) -> (Option<ChatRef>, bool) {
        let lead = goal.lead.as_ref();
        if lead.is_some_and(|lead| !self.hears_of(&lead.worker)) {
            return (None, false);
        }
        if let Some(chat) = &goal.chat {
            return (Some(chat.clone()), true);
        }
        let recorded = goal.session.as_ref().zip(lead);
        let chat = recorded.and_then(|(session, lead)| self.record_of(&lead.worker, session));
        (chat, false)
    }

    /// The conversation `session` of an account's `worker` that is still there.
    pub(super) fn record_of(&self, worker: &TeamMemberRef, session: &str) -> Option<ChatRef> {
        let id = worker.account()?;
        self.crew.name_of(worker)?;
        Some(ChatRef {
            instance: account(id),
            session: session.to_ascii_lowercase(),
        })
    }

    fn landing(&self, landing: &cm_proto::CrewLanding) -> phone::CrewLanding {
        let cm_proto::CrewLanding {
            state,
            into,
            ahead,
            commit,
            at,
            by,
            problem,
            files,
            dismissed: _,
        } = landing;
        // No phone knows of what the person set aside: it hears how far ahead the branch is.
        let is_dismissed = landing.is_dismissed();
        phone::CrewLanding {
            state: words::landing_state(if is_dismissed {
                CrewLandingState::Open
            } else {
                *state
            }),
            into: name_of(into),
            ahead: *ahead,
            commit: commit.clone(),
            at: *at,
            by: by.map(words::actor),
            problem: problem
                .filter(|_| !is_dismissed)
                .map(words::landing_problem),
            files: if is_dismissed {
                Vec::new()
            } else {
                self.files(files)
            },
        }
    }
}

/// What the goal itself waits for the person to do; what its tasks need is in its counts.
pub(crate) fn need_of(goal: &cm_proto::CrewGoal) -> Option<phone::CrewGoalNeed> {
    use phone::CrewGoalNeed as Need;
    if goal.is_archived {
        return None;
    }
    if goal.menu_since.is_some() {
        return Some(Need::Menu);
    }
    let waiting = goal
        .waiting
        .as_ref()
        .filter(|_| goal.state == CrewGoalState::Waiting);
    if let Some(waiting) = waiting {
        use CrewGoalWaitReason as Reason;
        let is_soon_over = match waiting.why {
            Some(CrewGoalWaitWhy::RecordsNotMounted) => !has_waited_long(goal),
            Some(CrewGoalWaitWhy::TimedOut) => waiting.until.is_some(),
            _ => false,
        };
        let need = match waiting.reason {
            Reason::NeedsAuthorization => Some(Need::Authorize),
            _ if waiting.wider.is_some() => Some(Need::Folder),
            // It goes on by itself once they are in its Linux, or that has less to do.
            _ if is_soon_over => None,
            Reason::NoLead
            | Reason::SignedOut
            | Reason::Held
            | Reason::FolderNotShared
            | Reason::ClaudeNotReady
            | Reason::Unavailable => Some(Need::NoLead),
            // They go on by themselves.
            Reason::SeatsFull
            | Reason::Resting
            | Reason::Paused
            | Reason::Memory
            | Reason::Chats => None,
        };
        if need.is_some() {
            return need;
        }
    }
    let landing = goal
        .landing
        .as_ref()
        .filter(|landing| landing.state == CrewLandingState::Blocked && !landing.is_dismissed())?;
    match landing.problem? {
        CrewLandingProblem::AskFirst => Some(Need::AskFirst),
        // Only the person can commit their own changes, or switch the folder back.
        CrewLandingProblem::Dirty | CrewLandingProblem::BranchChanged => Some(Need::Landing),
        CrewLandingProblem::Conflict | CrewLandingProblem::Git => None,
    }
}

/// Whether nothing of the goal changed for as long as a phone is not told of its wait for its
/// conversations.
fn has_waited_long(goal: &cm_proto::CrewGoal) -> bool {
    let waited = Timestamp::now().duration_since(goal.updated_at);
    Duration::try_from(waited).is_ok_and(|waited| waited >= RECORDS_AFTER)
}
