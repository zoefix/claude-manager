//! What each old row becomes.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use cm_model::{Language, Provider};
use cm_proto::{
    ApiError, CrewClosed, CrewClosedHow, CrewGoalState, CrewLanding, CrewLandingState, CrewOutcome,
    CrewSpeaker, CrewStop, CrewStopReason, CrewTaskState, CrewWorkspace, MAX_CREW_NAME_CHARS,
    MAX_CREW_NOTE_CHARS, MAX_CREW_SEATS, TeamActor, TeamLanding,
};
use cm_store::{
    CrewConversion, CrewConvertedTask, CrewGoalRecord, CrewHistoryRecord, CrewMemberRecord,
    CrewMessageRecord, CrewProjectRecord, CrewTaskRecord, TeamJobRecord, TeamRecord,
    TeamRoleRecord, TeamWorkerRecord,
};
use jiff::Timestamp;

use super::names::{preset_name, records};
use super::{Old, Picture, has_picture};
use crate::crew::board::record::{from_json, json, word};
use crate::crew::ids;

const LEAD: &str = "lead";
const MAX_SUMMARY_CHARS: usize = 400;

/// One old team while it becomes a project.
struct Cards {
    record: CrewProjectRecord,
    /// The card a role's worker became.
    by_role: HashMap<(String, String), usize>,
}

pub(super) fn plan(
    old: &Old,
    language: Language,
    now: Timestamp,
) -> Result<(CrewConversion, Vec<Picture>), ApiError> {
    let mut taken: HashSet<String> = old
        .teams
        .iter()
        .map(|team| team.id.clone())
        .chain(old.goals.iter().map(|goal| goal.id.clone()))
        .collect();
    let mut conversion = CrewConversion::default();
    let mut pictures = Vec::new();
    for team in &old.teams {
        let cards = project(old, team, language, now, &mut taken, &mut pictures)?;
        if let Some((text, by, at)) = old.memories.get(&team.id) {
            conversion
                .handbooks
                .push((team.id.clone(), text.clone(), by.clone(), *at));
        }
        for goal in old.goals.iter().filter(|goal| goal.team == team.id) {
            conversion.goals.push(goal_record(old, goal));
        }
        add_tasks(
            old,
            team,
            &cards,
            language,
            &mut taken,
            &mut conversion,
            now,
        )?;
        conversion.projects.push(cards.record);
    }
    super::notes::add(&mut conversion, now);
    conversion.paused = old.paused;
    Ok((conversion, pictures))
}

fn project(
    old: &Old,
    team: &TeamRecord,
    language: Language,
    now: Timestamp,
    taken: &mut HashSet<String>,
    pictures: &mut Vec<Picture>,
) -> Result<Cards, ApiError> {
    let mut members: Vec<CrewMemberRecord> = Vec::new();
    let mut by_role = HashMap::new();
    for role in &team.roles {
        for member in &role.members {
            let id = ids::short(b'm', |id| taken.contains(id))?;
            taken.insert(id.clone());
            let is_lead = role.id == LEAD && matches!(member.worker, TeamWorkerRecord::Account(_));
            if has_picture(&role.avatar) {
                pictures.push(Picture {
                    project: team.id.clone(),
                    role: role.id.clone(),
                    member: id.clone(),
                });
            }
            by_role.insert((role.id.clone(), member.worker.key()), members.len());
            members.push(CrewMemberRecord {
                name: free_name(&role_name(role, language), &members),
                id,
                avatar: role.avatar.clone(),
                worker: member.worker.clone(),
                worker_name: member.name.clone(),
                is_lead,
                model: member.model.clone().or_else(|| role.model.clone()),
                effort: member.effort.clone().or_else(|| role.effort.clone()),
                tier: None,
                seats: member.concurrency.clamp(1, MAX_CREW_SEATS),
                note: note_of(role),
                engine: None,
                is_held: old.held.contains(&member.worker),
                held_by: None,
                template: None,
            });
        }
    }
    Ok(Cards {
        record: CrewProjectRecord {
            id: team.id.clone(),
            name: team.name.clone(),
            from_account: team.from_account,
            folders: json(&team.folders),
            capacities: "[]".into(),
            ask_before_landing: team.ask_before_landing,
            members,
            settings: None,
            created_at: team.created_at,
            updated_at: now,
        },
        by_role,
    })
}

fn role_name(role: &TeamRoleRecord, language: Language) -> String {
    let name = role
        .name
        .as_deref()
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| preset_name(&role.id, language));
    name.chars().take(MAX_CREW_NAME_CHARS).collect()
}

/// The role's name, with a number when a card of the project has it.
fn free_name(name: &str, members: &[CrewMemberRecord]) -> String {
    let is_taken = |name: &str| {
        members
            .iter()
            .any(|member| member.name.to_lowercase() == name.to_lowercase())
    };
    if !is_taken(name) {
        return name.to_owned();
    }
    (2_u32..)
        .map(|number| {
            let suffix = format!(" {number}");
            let room = MAX_CREW_NAME_CHARS - suffix.chars().count();
            let head: String = name.chars().take(room).collect();
            format!("{head}{suffix}")
        })
        .find(|name| !is_taken(name))
        .unwrap_or_else(|| name.to_owned())
}

/// What a role the person added does, for 駕駛員; a preset's own words need no note.
fn note_of(role: &TeamRoleRecord) -> Option<String> {
    let duty = role.duty.as_deref()?.trim();
    let note: String = duty.chars().take(MAX_CREW_NOTE_CHARS).collect();
    (!note.is_empty() && crate::teams::secrets::secret_line(&note).is_none()).then_some(note)
}

/// Whether `folder` is `repository` or a folder in it.
pub(super) fn is_within(folder: &str, repository: &str) -> bool {
    !repository.is_empty() && Path::new(folder).starts_with(repository)
}

fn goal_record(old: &Old, goal: &cm_store::TeamGoalRecord) -> CrewGoalRecord {
    let of_goal = || {
        old.integrations
            .iter()
            .filter(|integration| integration.goal == goal.id)
    };
    // The goal's own folder first; a goal has one branch now.
    let integration = of_goal()
        .find(|integration| is_within(&goal.folder, &integration.repository))
        .or_else(|| of_goal().next());
    let landing = integration.and_then(|integration| {
        let landed: TeamLanding = from_json(integration.landed.as_deref()?)?;
        Some(CrewLanding {
            state: CrewLandingState::Landed,
            into: landed.into,
            ahead: 0,
            commit: Some(landed.commit),
            at: Some(landed.at),
            by: Some(landed.by),
            problem: None,
            files: Vec::new(),
            dismissed: None,
        })
    });
    CrewGoalRecord {
        id: goal.id.clone(),
        project: goal.team.clone(),
        title: goal.title.clone(),
        folder: goal.folder.clone(),
        session: goal.session.clone(),
        lead: goal.lead,
        lead_provider: Provider::Claude,
        state: word(&CrewGoalState::Idle),
        lead_changes: goal.lead_changes.clone(),
        repository: integration.map(|integration| integration.repository.clone()),
        branch: integration.map(|integration| integration.branch.clone()),
        base: integration.map(|integration| integration.base.clone()),
        work_branch: integration.and_then(|integration| integration.work_branch.clone()),
        worktree: integration.and_then(|integration| integration.worktree.clone()),
        landing: landing.as_ref().map(json),
        is_archived: goal.is_archived,
        created_at: goal.created_at,
        updated_at: goal.updated_at,
    }
}

fn add_tasks(
    old: &Old,
    team: &TeamRecord,
    cards: &Cards,
    language: Language,
    taken: &mut HashSet<String>,
    conversion: &mut CrewConversion,
    now: Timestamp,
) -> Result<(), ApiError> {
    let mut jobs: Vec<&TeamJobRecord> = old
        .jobs
        .iter()
        .filter(|job| job.team.as_deref() == Some(team.id.as_str()))
        .collect();
    jobs.sort_by(|left, right| {
        left.created_at
            .cmp(&right.created_at)
            .then_with(|| left.id.cmp(&right.id))
    });
    let mut records_goal: Option<String> = None;
    for (rank, job) in jobs.into_iter().enumerate() {
        let goal = job
            .goal
            .clone()
            .filter(|goal| conversion.goals.iter().any(|found| found.id == *goal));
        let goal = match (goal, &records_goal) {
            (Some(goal), _) => goal,
            (None, Some(goal)) => goal.clone(),
            (None, None) => {
                let id = ids::short(b'o', |id| taken.contains(id))?;
                taken.insert(id.clone());
                conversion
                    .goals
                    .push(records_goal_of(team, id.clone(), records(language), now));
                records_goal = Some(id.clone());
                id
            }
        };
        let rank = i64::try_from(rank).unwrap_or(i64::MAX);
        let place = conversion
            .goals
            .iter()
            .find(|found| found.id == goal)
            .and_then(|goal| goal.repository.clone().or(Some(goal.folder.clone())))
            .unwrap_or_default();
        // A goal has one repository now; a task of another can only be read.
        let is_elsewhere = !job.folder.is_empty()
            && !is_within(&job.folder, &place)
            && !is_within(&place, &job.folder);
        let made = Made {
            goal,
            rank,
            is_elsewhere,
        };
        conversion
            .tasks
            .push(task(old, team, cards, job, made, language));
    }
    Ok(())
}

/// Where the tasks that belong to no goal are kept: those of before teams.
fn records_goal_of(team: &TeamRecord, id: String, title: &str, now: Timestamp) -> CrewGoalRecord {
    CrewGoalRecord {
        id,
        project: team.id.clone(),
        title: title.to_owned(),
        folder: team.folders.first().cloned().unwrap_or_default(),
        session: None,
        lead: None,
        lead_provider: Provider::Claude,
        state: word(&CrewGoalState::Idle),
        lead_changes: "[]".into(),
        repository: None,
        branch: None,
        base: None,
        work_branch: None,
        worktree: None,
        landing: None,
        is_archived: true,
        created_at: team.created_at,
        updated_at: now,
    }
}

/// What the task was when the daemon last ended.
enum Was {
    Unfinished(&'static str),
    Closed(CrewClosedHow, Option<CrewOutcome>, Option<String>),
}

fn was(old: &Old, job: &TeamJobRecord) -> Was {
    let merge = old.merges.iter().find(|item| item.job == job.id);
    let state = match job.state.as_str() {
        "done" => match merge {
            Some(item) if item.state == "merged" => {
                return Was::Closed(
                    CrewClosedHow::Merged,
                    Some(CrewOutcome::Succeeded),
                    item.merge_commit.clone(),
                );
            }
            // Accepted, and still in the old merge queue: 駕駛員 merges it now.
            Some(_) if !job.is_legacy => "accepted, not merged",
            _ => {
                return Was::Closed(CrewClosedHow::Accepted, Some(CrewOutcome::Succeeded), None);
            }
        },
        "failed" => return Was::Closed(CrewClosedHow::Kept, Some(CrewOutcome::Failed), None),
        "cancelled" => return Was::Closed(CrewClosedHow::Kept, None, None),
        "queued" => "waiting",
        "review" => "reported, not reviewed",
        "changes_requested" => "sent back",
        "waiting_answer" => "asking",
        "paused" | "pausing" => "paused",
        _ => "working",
    };
    if job.is_legacy {
        // Never goes on: read-only.
        return Was::Closed(CrewClosedHow::Kept, None, None);
    }
    Was::Unfinished(state)
}

/// Where a task goes.
struct Made {
    goal: String,
    rank: i64,
    /// Its repository is not its goal's.
    is_elsewhere: bool,
}

fn task(
    old: &Old,
    team: &TeamRecord,
    cards: &Cards,
    job: &TeamJobRecord,
    made: Made,
    language: Language,
) -> CrewConvertedTask {
    let role = job
        .role
        .as_deref()
        .and_then(|role| team.roles.iter().find(|found| found.id == role));
    let ran = match (&job.helper, &job.agent) {
        (Some(account), _) => Some(TeamWorkerRecord::Account(*account)),
        (None, Some(agent)) => Some(TeamWorkerRecord::Agent(agent.clone())),
        (None, None) => None,
    };
    // One that never had a member goes to its role's first.
    let worker = ran
        .clone()
        .or_else(|| role.and_then(|role| role.members.first().map(|member| member.worker.clone())))
        .unwrap_or(TeamWorkerRecord::Account(job.leader));
    let card = job
        .role
        .as_ref()
        .and_then(|role| cards.by_role.get(&(role.clone(), worker.key())))
        .map(|at| &cards.record.members[*at])
        .filter(|card| !card.is_lead);
    let was = match was(old, job) {
        Was::Unfinished(_) if made.is_elsewhere => Was::Closed(CrewClosedHow::Kept, None, None),
        was => was,
    };
    let is_read_only = job.is_legacy || made.is_elsewhere;
    let whereabouts = made.is_elsewhere.then(|| {
        let at = filled(&job.branch).map_or_else(String::new, |branch| format!(" on {branch}"));
        format!(
            "its work is in another repository, {}{at}; it stays there",
            job.folder
        )
    });
    let (state, stop, outcome, closed, history) = match &was {
        Was::Unfinished(state) => (
            CrewTaskState::Stopped,
            Some(CrewStop {
                reason: CrewStopReason::Update,
                detail: Some(format!("before the update: {state}")),
                cause: None,
                plugin: None,
            }),
            None,
            None,
            vec![
                event(job.created_at, "created", None),
                event(job.updated_at, "stopped", Some((*state).to_owned())),
            ],
        ),
        Was::Closed(how, outcome, commit) => (
            CrewTaskState::Closed,
            None,
            *outcome,
            Some(CrewClosed {
                how: *how,
                commit: commit.clone(),
                by: TeamActor::Lead,
                at: job.updated_at,
                keeps_worktree: false,
                landed_at: None,
                plugin: None,
            }),
            vec![
                event(job.created_at, "created", None),
                event(job.updated_at, "closed", whereabouts.clone()),
            ],
        ),
    };
    let is_agent = matches!(worker, TeamWorkerRecord::Agent(_));
    let spec = job
        .spec
        .clone()
        .or_else(|| job.task.clone())
        .unwrap_or_default();
    let spec = match &job.criteria {
        Some(criteria) if !criteria.trim().is_empty() => {
            format!("{spec}\n\nDone when:\n{}", criteria.trim())
        }
        _ => spec,
    };
    let record = CrewTaskRecord {
        seq: 0,
        id: job.id.clone(),
        goal: made.goal,
        project: team.id.clone(),
        title: job.title.clone(),
        reference: None,
        member: card.map(|card| card.id.clone()),
        member_name: card.map_or_else(
            || role.map_or_else(|| job.helper_name.clone(), |role| role_name(role, language)),
            |card| card.name.clone(),
        ),
        worker_name: filled(&job.helper_name)
            .or_else(|| card.map(|card| card.worker_name.clone()))
            .unwrap_or_default(),
        worker: worker.key(),
        model: job
            .asked_model
            .clone()
            .or_else(|| card.and_then(|card| card.model.clone())),
        effort: job
            .asked_effort
            .clone()
            .or_else(|| card.and_then(|card| card.effort.clone())),
        tier: None,
        state: word(&state),
        rank: made.rank,
        question: None,
        stop: stop.as_ref().map(json),
        outcome: outcome.as_ref().map(word),
        summary: job
            .summary
            .as_deref()
            .map(|summary| crate::team::stream::clean(summary, MAX_SUMMARY_CHARS))
            .or_else(|| {
                let whereabouts = whereabouts.as_deref()?;
                Some(crate::team::stream::clean(whereabouts, MAX_SUMMARY_CHARS))
            }),
        closed: closed.as_ref().map(json),
        changes: None,
        depends_on: serde_json::from_str::<Vec<String>>(&job.depends_on)
            .map_or_else(|_| "[]".to_owned(), |ids| json(&ids)),
        uses: "[]".into(),
        workspace: word(&CrewWorkspace::Own),
        branch: filled(&job.branch).filter(|_| ran.is_some()),
        base: filled(&job.base),
        worktree: filled(&job.worktree).filter(|_| !job.cleaned && ran.is_some()),
        // Another member's conversation is of no use to this one.
        session: job.session_id.clone().filter(|_| ran.is_some()),
        has_transcript: is_agent && !job.is_legacy,
        is_read_only,
        created_at: job.created_at,
        started_at: job.run_started_at,
        settled_at: Some(job.updated_at),
        since: job.updated_at,
        scope: "[]".into(),
        variant: None,
        forked_from: None,
        review: None,
        standing: None,
        hand_in: None,
        verification: None,
    };
    let message = job
        .pending_message
        .as_deref()
        .map(str::trim)
        .filter(|text| !text.is_empty() && matches!(was, Was::Unfinished(_)))
        .map(|text| CrewMessageRecord {
            id: crate::crew::messages::message_id(),
            task: job.id.clone(),
            speaker: word(&CrewSpeaker::Lead),
            text: text
                .chars()
                .take(cm_proto::MAX_CREW_MESSAGE_BYTES / 4)
                .collect(),
            images: Vec::new(),
            at: job.updated_at,
        });
    CrewConvertedTask {
        task: record,
        spec,
        report: None,
        history,
        message,
    }
}

fn filled(text: &str) -> Option<String> {
    (!text.is_empty()).then(|| text.to_owned())
}

fn event(at: Timestamp, what: &str, text: Option<String>) -> CrewHistoryRecord {
    CrewHistoryRecord {
        at,
        speaker: None,
        what: what.to_owned(),
        text,
        plugin: None,
    }
}
