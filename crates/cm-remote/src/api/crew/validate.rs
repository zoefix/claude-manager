//! How the computer reads each of a phone's requests about 協作: strictly, and only as far as a
//! phone may go. What only the computer knows it checks itself.

use std::iter::once;

use cm_chat_proto::limits::{MAX_IMAGES, is_valid_key};
use cm_chat_proto::{ImageType, is_slash_command};

use super::{
    AddCrewMember, AnswerCrewTask, ApplyCrewLineup, BeginCrewImage, CloseCrewTask,
    CreateCrewProject, CrewAvatar, CrewChoicesQuery, CrewClosedHow, CrewGoalsQuery, CrewImageFor,
    CrewLineupsQuery, CrewMemberImageQuery, CrewTaskTextQuery, CrewTasksQuery, CrewTranscriptQuery,
    CrewWorkerRef, DeleteCrewProject, DismissCrewLineup, EndCrewRest, FinishCrewImage,
    FollowCrewTask, GetCrewGoal, GetCrewHandbook, GetCrewHostUsage, GetCrewOverview, GetCrewTask,
    GiveCrewFolder, HoldCrewMember, LandCrewGoal, ListCrewFolders, MergeCrewTasks, MoveCrewMember,
    MoveCrewTask, NewCrewMember, OpenCrewGoal, PauseCrew, RemoveCrewMember, ResumeCrew,
    SendCrewGoal, SendCrewTask, SetCrewHandbook, SetCrewMemberImage, StartCrewGoal, StopCrewGoal,
    StopCrewTask, UnfollowCrewTask, UnwatchCrew, UpdateCrewGoal, UpdateCrewMember,
    UpdateCrewProject, WatchCrew,
};
use crate::api::codec::{DecodeError, PhoneRequest, parse};
use crate::api::codex::{check_provider, require_codex};
use crate::api::error::ApiError;
use crate::api::granted::Granted;
use crate::api::limits::{
    CREW_GOALS_PAGE, CREW_TASKS_PAGE, CREW_TRANSCRIPT_PAGE, MAX_AVATAR_VERSION_LEN,
    MAX_CREW_CAPACITIES, MAX_CREW_FOLDERS, MAX_CREW_GOAL_TEXT_BYTES, MAX_CREW_HANDBOOK_BYTES,
    MAX_CREW_LINE_BYTES, MAX_CREW_LINEUP_CARDS, MAX_CREW_MERGES, MAX_CREW_MESSAGE_BYTES,
    MAX_CREW_SPARE_WORKTREES, MAX_IMAGE_BYTES,
};

fn is_id(text: &str, prefix: u8, lens: &[usize]) -> bool {
    let bytes = text.as_bytes();
    lens.contains(&bytes.len())
        && bytes.first() == Some(&prefix)
        && bytes
            .iter()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
}

pub(super) fn check(holds: bool, field: &str) -> Result<(), ApiError> {
    if holds {
        Ok(())
    } else {
        Err(ApiError::invalid(field))
    }
}

pub(super) fn project(id: &str) -> Result<(), ApiError> {
    check(is_id(id, b'g', &[6]), "project")
}

pub(super) fn member(field: &str, id: &str) -> Result<(), ApiError> {
    check(is_id(id, b'm', &[6]), field)
}

pub(crate) fn goal(id: &str) -> Result<(), ApiError> {
    check(is_id(id, b'o', &[6]), "goal")
}

/// A task's, also one from before the rewrite.
pub(crate) fn task(id: &str) -> Result<(), ApiError> {
    check(is_id(id, b't', &[5, 6]), "task")
}

/// A thread of a goal's board.
pub(super) fn thread(id: &str) -> Result<(), ApiError> {
    check(is_id(id, b'h', &[13]), "thread")
}

fn lineup(id: &str) -> Result<(), ApiError> {
    check(is_id(id, b'l', &[6]), "lineup")
}

pub(super) fn key(field: &str, text: &str) -> Result<(), ApiError> {
    check(is_valid_key(text), field)
}

pub(super) fn cursor(after: Option<&str>) -> Result<(), ApiError> {
    after.map_or(Ok(()), |after| key("after", after))
}

fn limit(limit: Option<u32>, most: u32) -> Result<(), ApiError> {
    check(
        limit.is_none_or(|limit| (1..=most).contains(&limit)),
        "limit",
    )
}

pub(super) fn bytes(field: &str, text: &str, most: usize) -> Result<(), ApiError> {
    if text.len() > most {
        return Err(ApiError::too_large(field, most));
    }
    Ok(())
}

pub(super) fn line(field: &str, text: Option<&str>) -> Result<(), ApiError> {
    text.map_or(Ok(()), |text| bytes(field, text, MAX_CREW_LINE_BYTES))
}

/// A message: something in it, at most `most` bytes and as many pictures as a message holds.
pub(super) fn message(text: &str, images: &[String], most: usize) -> Result<(), ApiError> {
    bytes("text", text, most)?;
    check(!(text.trim().is_empty() && images.is_empty()), "text")?;
    if images.len() > MAX_IMAGES {
        return Err(ApiError::too_large("images", MAX_IMAGES));
    }
    images.iter().try_for_each(|image| key("images", image))
}

fn folders(ids: &[String]) -> Result<(), ApiError> {
    if ids.len() > MAX_CREW_FOLDERS {
        return Err(ApiError::too_large("folders", MAX_CREW_FOLDERS));
    }
    ids.iter().try_for_each(|id| key("folders", id))
}

fn card(card: &NewCrewMember) -> Result<(), ApiError> {
    line("name", Some(&card.name))?;
    line("model", card.model.as_deref())?;
    line("effort", card.effort.as_deref())?;
    line("tier", card.tier.as_deref())?;
    line("note", card.note.as_deref())?;
    super::checks::card_extras(card)?;
    match &card.avatar {
        Some(CrewAvatar::Text { text, .. }) => check(text.chars().count() <= 2, "avatar"),
        Some(CrewAvatar::Image { version }) => check(is_version(version), "avatar"),
        _ => Ok(()),
    }
}

fn is_version(version: &str) -> bool {
    (1..=MAX_AVATAR_VERSION_LEN).contains(&version.len())
        && version.bytes().all(|byte| byte.is_ascii_alphanumeric())
}

/// `crew.tasks` as the first two versions read it.
pub(super) fn tasks_query(query: &CrewTasksQuery) -> Result<(), ApiError> {
    check(query.project.is_some() || query.goal.is_some(), "project")?;
    query.project.as_deref().map_or(Ok(()), project)?;
    query.goal.as_deref().map_or(Ok(()), goal)?;
    query
        .member
        .as_deref()
        .map_or(Ok(()), |id| member("member", id))?;
    line("text", query.text.as_deref())?;
    cursor(query.after.as_deref())?;
    limit(query.limit, CREW_TASKS_PAGE)
}

/// `crew.updateProject` as the first two versions read it.
pub(super) fn project_update(update: &UpdateCrewProject) -> Result<(), ApiError> {
    project(&update.project)?;
    line("name", update.name.as_deref())?;
    if let Some(ids) = &update.folders {
        check(!ids.is_empty(), "folders")?;
        folders(ids)?;
    }
    if let Some(capacities) = &update.capacities {
        if capacities.len() > MAX_CREW_CAPACITIES {
            return Err(ApiError::too_large("capacities", MAX_CREW_CAPACITIES));
        }
        for capacity in capacities {
            line("capacities", Some(&capacity.name))?;
        }
    }
    check(
        update
            .spare_worktrees
            .is_none_or(|spare| spare <= MAX_CREW_SPARE_WORKTREES),
        "spareWorktrees",
    )
}

/// Reads the body as the type says, then holds it to `check`.
macro_rules! reads {
    ($($request:ty { $name:ident => $check:expr })*) => {$(
        impl PhoneRequest for $request {
            fn parse(body: &[u8]) -> Result<Self, DecodeError> {
                let $name: Self = parse(body)?;
                let checked: Result<(), ApiError> = $check;
                checked?;
                Ok($name)
            }
        }
    )*};
}

pub(super) use reads;

reads! {
    GetCrewOverview { get => cursor(get.after.as_deref()) }
    WatchCrew { watch => Ok(()) }
    UnwatchCrew { unwatch => Ok(()) }
    PauseCrew { pause => Ok(()) }
    ResumeCrew { resume => Ok(()) }
    GetCrewHostUsage { get => Ok(()) }
    ListCrewFolders { list => Ok(()) }
    CrewGoalsQuery { query => {
        project(&query.project)?;
        cursor(query.after.as_deref())?;
        limit(query.limit, CREW_GOALS_PAGE)
    } }
    GetCrewGoal { get => goal(&get.goal) }
    StartCrewGoal { start => {
        key("key", &start.key)?;
        project(&start.project)?;
        message(&start.text, &start.images, MAX_CREW_GOAL_TEXT_BYTES)?;
        start.folder.as_deref().map_or(Ok(()), |folder| key("folder", folder))?;
        start.lead.as_deref().map_or(Ok(()), |lead| member("lead", lead))
    } }
    OpenCrewGoal { open => goal(&open.goal) }
    SendCrewGoal { send => {
        key("key", &send.key)?;
        goal(&send.goal)?;
        message(&send.text, &send.images, MAX_CREW_GOAL_TEXT_BYTES)?;
        // The desktop's alone, as in any conversation.
        if is_slash_command(&send.text) {
            return Err(ApiError::unsupported("slashCommand").into());
        }
        Ok(())
    } }
    UpdateCrewGoal { update => {
        goal(&update.goal)?;
        line("title", update.title.as_deref())
    } }
    StopCrewGoal { stop => goal(&stop.goal) }
    LandCrewGoal { land => goal(&land.goal) }
    GetCrewTask { get => task(&get.task) }
    CrewTaskTextQuery { query => task(&query.task) }
    CrewTranscriptQuery { query => {
        task(&query.task)?;
        check(!(query.after.is_some() && query.before.is_some()), "before")?;
        limit(query.limit, CREW_TRANSCRIPT_PAGE)
    } }
    FollowCrewTask { follow => task(&follow.task) }
    UnfollowCrewTask { unfollow => task(&unfollow.task) }
    SendCrewTask { send => {
        key("key", &send.key)?;
        task(&send.task)?;
        message(&send.text, &send.images, MAX_CREW_MESSAGE_BYTES)
    } }
    AnswerCrewTask { answer => {
        task(&answer.task)?;
        key("question", &answer.question)?;
        message(&answer.answer, &[], MAX_CREW_MESSAGE_BYTES)
            .map_err(|error| match error {
                ApiError::TooLarge { limit, .. } => ApiError::TooLarge {
                    field: "answer".to_owned(),
                    limit,
                },
                _ => ApiError::invalid("answer"),
            })
    } }
    StopCrewTask { stop => task(&stop.task) }
    MoveCrewTask { moved => {
        task(&moved.task)?;
        member("member", &moved.member)
    } }
    MergeCrewTasks { merge => {
        check(!merge.tasks.is_empty(), "tasks")?;
        if merge.tasks.len() > MAX_CREW_MERGES {
            return Err(ApiError::too_large("tasks", MAX_CREW_MERGES).into());
        }
        merge.tasks.iter().try_for_each(|id| task(id))
    } }
    CloseCrewTask { close => {
        task(&close.task)?;
        // Merging is `crew.mergeTasks`.
        check(close.how != CrewClosedHow::Merged, "how")
    } }
    DeleteCrewProject { delete => project(&delete.project) }
    RemoveCrewMember { remove => {
        project(&remove.project)?;
        member("member", &remove.member)
    } }
    MoveCrewMember { moved => {
        project(&moved.project)?;
        member("member", &moved.member)?;
        moved.before.as_deref().map_or(Ok(()), |before| member("before", before))
    } }
    HoldCrewMember { hold => {
        project(&hold.project)?;
        member("member", &hold.member)
    } }
    SetCrewMemberImage { set => {
        project(&set.project)?;
        member("member", &set.member)?;
        set.upload.as_deref().map_or(Ok(()), |upload| key("upload", upload))?;
        check(set.crop.is_none_or(|crop| crop.size > 0), "crop")?;
        check(set.crop.is_none() || set.upload.is_some(), "crop")
    } }
    CrewMemberImageQuery { query => {
        project(&query.project)?;
        member("member", &query.member)?;
        check(query.version.as_deref().is_none_or(is_version), "version")
    } }
    GetCrewHandbook { get => project(&get.project) }
    SetCrewHandbook { set => {
        project(&set.project)?;
        bytes("text", &set.text, MAX_CREW_HANDBOOK_BYTES)
    } }
    GiveCrewFolder { give => {
        project(&give.project)?;
        key("folder", &give.folder)
    } }
    CrewLineupsQuery { query => project(&query.project) }
    DismissCrewLineup { dismiss => lineup(&dismiss.lineup) }
    BeginCrewImage { begin => {
        match &begin.owner {
            CrewImageFor::Project { project: id } => project(id)?,
            CrewImageFor::Goal { goal: id } => goal(id)?,
            CrewImageFor::Task { task: id } => task(id)?,
            CrewImageFor::Member { project: id, member: card } => {
                project(id)?;
                member("member", card)?;
            }
        }
        if begin.media_type == ImageType::Unknown {
            return Err(ApiError::unsupported("mediaType").into());
        }
        let size = usize::try_from(begin.bytes).unwrap_or(usize::MAX);
        if size > MAX_IMAGE_BYTES {
            return Err(ApiError::too_large("bytes", MAX_IMAGE_BYTES).into());
        }
        check(size > 0, "bytes")
    } }
    FinishCrewImage { finish => key("upload", &finish.upload) }
}

impl PhoneRequest for CreateCrewProject {
    fn parse(body: &[u8]) -> Result<Self, DecodeError> {
        Self::parse_granted(body, &Granted::none())
    }

    fn parse_granted(body: &[u8], granted: &Granted) -> Result<Self, DecodeError> {
        let create: Self = parse(body)?;
        key("key", &create.key)?;
        line("name", create.name.as_deref())?;
        check(!create.folders.is_empty(), "folders")?;
        folders(&create.folders)?;
        check_provider(create.lead_provider, granted)?;
        let names_a_lead = create.lead.is_some() || create.lead_provider.is_none();
        check(names_a_lead, "leadProvider")?;
        Ok(create)
    }
}

/// As [`reads`], for what names workers: an account's Codex is one only for a session given
/// [`PhoneFeature::Codex`](crate::api::PhoneFeature::Codex).
macro_rules! reads_workers {
    ($($request:ty { $name:ident: $workers:expr => $check:expr })*) => {$(
        impl PhoneRequest for $request {
            fn parse(body: &[u8]) -> Result<Self, DecodeError> {
                Self::parse_granted(body, &Granted::none())
            }

            fn parse_granted(body: &[u8], granted: &Granted) -> Result<Self, DecodeError> {
                let $name: Self = parse(body)?;
                let checked: Result<(), ApiError> = $check;
                checked?;
                if $workers.any(|worker| matches!(worker, CrewWorkerRef::Codex(_))) {
                    require_codex(granted)?;
                }
                Ok($name)
            }
        }
    )*};
}

reads_workers! {
    CrewChoicesQuery { query: once(&query.worker) => Ok(()) }
    EndCrewRest { end: once(&end.worker) => Ok(()) }
    AddCrewMember { add: once(&add.member.worker) => {
        key("key", &add.key)?;
        project(&add.project)?;
        card(&add.member)
    } }
    UpdateCrewMember { update: once(&update.member.worker) => {
        project(&update.project)?;
        member("id", &update.id)?;
        card(&update.member)
    } }
    ApplyCrewLineup { apply: apply.members.iter().flatten().map(|card| &card.worker) => {
        lineup(&apply.lineup)?;
        if let Some(members) = &apply.members {
            if members.len() > MAX_CREW_LINEUP_CARDS {
                return Err(ApiError::too_large("members", MAX_CREW_LINEUP_CARDS).into());
            }
            members.iter().try_for_each(card)?;
        }
        Ok(())
    } }
}
