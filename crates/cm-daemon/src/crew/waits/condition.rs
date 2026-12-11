//! A watch's condition: what was asked, how it is kept, and how it reads in words.

use cm_proto::{
    ApiError, CrewCondition, CrewWatch, DEFAULT_CREW_WATCH_HOURS, MAX_CREW_WATCH_FILES,
    MAX_CREW_WATCH_HOURS, MAX_CREW_WATCH_NOTE_CHARS, MAX_CREW_WATCH_TEXT_CHARS,
};
use cm_store::CrewWatchRecord;
use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};

use super::repeat::Repeat;
use super::send::ThenSend;
use crate::crew::board::record::{from_json, from_word};
use crate::crew::directory::validate::invalid;

/// Longest path or job id taken.
const MAX_PATH_BYTES: usize = 4096;
const MAX_JOB_CHARS: usize = 64;

/// The condition fields `watch` and `wait` share; empty strings count as absent.
pub(super) struct Fields<'a> {
    pub(super) at: Option<&'a str>,
    pub(super) after_minutes: Option<u32>,
    pub(super) file: Option<&'a str>,
    pub(super) files: &'a [String],
    pub(super) log: Option<&'a str>,
    pub(super) contains: Option<&'a str>,
    pub(super) pid: Option<u32>,
    pub(super) job: Option<&'a str>,
}

/// One condition as asked, before this computer was looked at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Wanted {
    Time(Timestamp),
    File(String),
    /// Two or more.
    Files(Vec<String>),
    Log {
        path: String,
        contains: String,
    },
    Process(u32),
    Job(String),
}

/// How a condition is kept: with what its subject was then (for one that repeats, when it last
/// held), and who waits.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Kept {
    pub(super) condition: CrewCondition,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) mark: Option<Mark>,
    /// Of `Files`: what each was when asked, in their order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) marks: Vec<Option<Mark>>,
    /// A member's wait: its card and conversation then, as a task moved since waits no more.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) member: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) session: Option<String>,
    /// A lead's watch that goes on after it holds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) repeat: Option<Repeat>,
    /// Words sent to a task of the goal, as the lead's own, each time it holds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) then_send: Option<ThenSend>,
}

/// What the subject was when asked; a file with no mark was not there.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", rename_all_fields = "camelCase")]
pub(super) enum Mark {
    File {
        len: u64,
        modified_ns: u64,
    },
    /// When the process started, so that its number taken again is not it.
    Process {
        start_us: u64,
    },
}

impl Kept {
    pub(super) fn read(text: &str) -> Option<Self> {
        from_json(text)
    }
}

/// Exactly one condition of what was asked.
pub(super) fn wanted(fields: &Fields<'_>, now: Timestamp) -> Result<Wanted, ApiError> {
    let (at, file, log, job) = (
        given(fields.at),
        given(fields.file),
        given(fields.log),
        given(fields.job),
    );
    let contains = fields.contains.filter(|text| !text.is_empty());
    let mut files: Vec<&str> = fields
        .files
        .iter()
        .filter_map(|file| given(Some(file.as_str())))
        .collect();
    files.dedup();
    let count = [
        at.is_some(),
        fields.after_minutes.is_some(),
        file.is_some(),
        !files.is_empty(),
        log.is_some(),
        fields.pid.is_some(),
        job.is_some(),
    ]
    .into_iter()
    .filter(|is_given| *is_given)
    .count();
    if count != 1 {
        return Err(invalid(
            "condition",
            "count",
            "give exactly one of at, after_minutes, file, files, log with contains, pid or job",
        ));
    }
    if log.is_none() && contains.is_some() {
        return Err(invalid("contains", "alone", "contains goes with log"));
    }
    if let Some(at) = at {
        return time(at, now);
    }
    if let Some(minutes) = fields.after_minutes {
        return after(minutes, now);
    }
    if let Some(file) = file {
        return Ok(Wanted::File(path("file", file)?));
    }
    if !files.is_empty() {
        return any_of(&files);
    }
    if let Some(log) = log {
        let Some(contains) = contains else {
            return Err(invalid("contains", "empty", "log needs contains"));
        };
        return Ok(Wanted::Log {
            path: path("log", log)?,
            contains: searched(contains)?,
        });
    }
    if let Some(pid) = fields.pid {
        if pid == 0 {
            return Err(invalid("pid", "unknown", "pid is a process id, above 0"));
        }
        return Ok(Wanted::Process(pid));
    }
    let job = job.unwrap_or_default();
    if job.chars().count() > MAX_JOB_CHARS {
        return Err(invalid("job", "unknown", "there is no such job"));
    }
    Ok(Wanted::Job(job.to_owned()))
}

fn given(text: Option<&str>) -> Option<&str> {
    text.map(str::trim).filter(|text| !text.is_empty())
}

fn time(at: &str, now: Timestamp) -> Result<Wanted, ApiError> {
    let at: Timestamp = at.parse().map_err(|_| {
        invalid(
            "at",
            "format",
            "at is an RFC 3339 time with its offset, such as 2026-01-31T18:00:00+09:00",
        )
    })?;
    if at.duration_since(now) > SignedDuration::from_hours(i64::from(MAX_CREW_WATCH_HOURS)) {
        return Err(too_far("at"));
    }
    Ok(Wanted::Time(at))
}

fn after(minutes: u32, now: Timestamp) -> Result<Wanted, ApiError> {
    if minutes == 0 {
        return Err(invalid(
            "after_minutes",
            "range",
            "after_minutes is 1 or more",
        ));
    }
    if minutes > MAX_CREW_WATCH_HOURS * 60 {
        return Err(too_far("after_minutes"));
    }
    let wait = SignedDuration::from_mins(i64::from(minutes));
    now.checked_add(wait)
        .map(Wanted::Time)
        .map_err(|_| too_far("after_minutes"))
}

fn too_far(field: &str) -> ApiError {
    let days = MAX_CREW_WATCH_HOURS / 24;
    invalid(field, "range", format!("at most {days} days ahead"))
}

fn any_of(files: &[&str]) -> Result<Wanted, ApiError> {
    if files.len() > MAX_CREW_WATCH_FILES {
        return Err(invalid(
            "files",
            "too_many",
            format!("files is at most {MAX_CREW_WATCH_FILES} paths"),
        ));
    }
    let mut paths = files
        .iter()
        .map(|file| path("files", file))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(match paths.len() {
        1 => Wanted::File(paths.remove(0)),
        _ => Wanted::Files(paths),
    })
}

fn path(field: &str, text: &str) -> Result<String, ApiError> {
    if text.len() > MAX_PATH_BYTES || text.chars().any(char::is_control) {
        return Err(invalid(
            field,
            "path",
            format!("{field} is not a file path"),
        ));
    }
    Ok(text.to_owned())
}

fn searched(text: &str) -> Result<String, ApiError> {
    if text.chars().count() > MAX_CREW_WATCH_TEXT_CHARS {
        return Err(invalid(
            "contains",
            "too_long",
            format!("contains is longer than {MAX_CREW_WATCH_TEXT_CHARS} characters"),
        ));
    }
    if text
        .chars()
        .any(|character| character.is_control() && character != '\t')
    {
        return Err(invalid(
            "contains",
            "control",
            "contains is text of one line",
        ));
    }
    Ok(text.to_owned())
}

/// When a watch is given up on: a time is its own deadline.
pub(super) fn deadline(
    wanted: &Wanted,
    hours: Option<u32>,
    now: Timestamp,
) -> Result<Timestamp, ApiError> {
    let hours = hours.unwrap_or(DEFAULT_CREW_WATCH_HOURS);
    if !(1..=MAX_CREW_WATCH_HOURS).contains(&hours) {
        return Err(invalid(
            "hours",
            "range",
            format!("hours is 1 to {MAX_CREW_WATCH_HOURS}"),
        ));
    }
    if let Wanted::Time(at) = wanted {
        return Ok(*at);
    }
    let span = SignedDuration::from_hours(i64::from(hours));
    Ok(now.checked_add(span).unwrap_or(Timestamp::MAX))
}

/// A note on one line, as long as one may be.
pub(super) fn note(text: Option<&str>) -> Option<String> {
    let text = text?.split_whitespace().collect::<Vec<_>>().join(" ");
    Some(crate::team::stream::clean(&text, MAX_CREW_WATCH_NOTE_CHARS))
        .filter(|text| !text.is_empty())
}

/// What is waited for, after "waits for".
pub(in crate::crew) fn words(condition: &CrewCondition) -> String {
    match condition {
        CrewCondition::Time { at } => format!("the time {at}"),
        CrewCondition::File { path } => format!("the file {path} to appear or change"),
        CrewCondition::Files { paths } => {
            format!("one of the files {} to appear or change", paths.join(", "))
        }
        CrewCondition::Log { path, contains } => {
            format!("{path} to contain \"{contains}\"")
        }
        CrewCondition::Process { pid } => format!("process {pid} to end"),
        CrewCondition::Job { job } => format!("job {} to end", job_name(job)),
    }
}

/// A job as its session names it, from the daemon's id of it.
pub(super) fn job_name(job: &str) -> &str {
    job.rsplit_once('.').map_or(job, |(_, name)| name)
}

pub(super) fn view(record: CrewWatchRecord) -> Option<CrewWatch> {
    let kept = Kept::read(&record.condition)?;
    Some(CrewWatch {
        condition: kept.condition,
        state: from_word(&record.state)?,
        id: record.id,
        project: record.project,
        goal: record.goal,
        task: record.task,
        note: record.note,
        deadline: record.deadline,
        detail: record.detail,
        at: record.created_at,
        ended_at: record.ended_at,
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use pretty_assertions::assert_eq;

    use super::*;

    #[test]
    fn a_condition_is_exactly_one_and_its_time_is_near() {
        let now: Timestamp = "2026-01-01T00:00:00Z".parse().unwrap();
        let none = Fields {
            at: Some("  "),
            after_minutes: None,
            file: Some(""),
            files: &[],
            log: None,
            contains: None,
            pid: None,
            job: None,
        };
        assert!(wanted(&none, now).is_err());
        let at = Fields {
            at: Some("2026-01-01T10:00:00+09:00"),
            ..none
        };
        let asked = wanted(&at, now).unwrap();
        assert_eq!(asked, Wanted::Time("2026-01-01T01:00:00Z".parse().unwrap()));
        assert_eq!(
            deadline(&asked, None, now).unwrap(),
            "2026-01-01T01:00:00Z".parse::<Timestamp>().unwrap()
        );
        let far = Fields {
            at: Some("2026-03-01T00:00:00Z"),
            file: None,
            ..at
        };
        assert!(wanted(&far, now).is_err());
        let paths = ["a.done".to_owned(), " ".to_owned(), "a.failed".to_owned()];
        let files = Fields {
            at: None,
            files: &paths,
            ..none
        };
        assert_eq!(
            wanted(&files, now).unwrap(),
            Wanted::Files(vec!["a.done".into(), "a.failed".into()])
        );
        let one = ["a.done".to_owned(), "a.done".to_owned()];
        let files = Fields {
            files: &one,
            ..files
        };
        assert_eq!(wanted(&files, now).unwrap(), Wanted::File("a.done".into()));
        let many: Vec<String> = (0..9).map(|index| format!("{index}.done")).collect();
        let files = Fields {
            files: &many,
            ..files
        };
        assert!(wanted(&files, now).is_err());
        assert_eq!(job_name("0192-aaaa.j3"), "j3");
        assert_eq!(note(Some(" two\n words ")).as_deref(), Some("two words"));
    }
}
