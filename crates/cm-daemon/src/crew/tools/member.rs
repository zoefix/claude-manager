//! A member's tools: `ask`, `report`, `board`, `wait`, `job`, `note`, `machines`.

use std::sync::Arc;

use cm_proto::{
    ApiError, CrewEventKind, CrewOutcome, CrewQuestion, CrewQuestionKind, CrewQuestionTo,
    CrewReportCard, CrewSpeaker, CrewTaskState, MAX_CREW_COMMAND_CHARS,
    MAX_CREW_COMMAND_SUMMARY_CHARS, MAX_CREW_MESSAGE_BYTES, MAX_CREW_REPORT_CHARS,
};
use jiff::Timestamp;
use serde::Deserialize;
use serde_json::{Value, json};

use super::member_schema::MAX_OPTIONS;
use super::{card, invalid_arguments, unknown_tool};
use crate::crew::Crew;
use crate::crew::allow::Allowed;
use crate::crew::asks::held_always;
use crate::crew::asks::notice::Held;
use crate::crew::board::Reported;
use crate::crew::board::record::json as to_json;
use crate::crew::board::state::Event;
use crate::crew::directory::validate::{self, invalid};
use crate::crew::jobs::JobArgs;
use crate::crew::persist::task_not_found;
use crate::crew::run::report::Written;
use crate::crew::waits::WaitArgs;

const MAX_SUMMARY_CHARS: usize = 400;
const MAX_NOTE_CHARS: usize = 300;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Ask {
    question: String,
    #[serde(default)]
    options: Vec<String>,
    #[serde(default)]
    to: Option<CrewQuestionTo>,
    #[serde(default)]
    command: Option<String>,
    /// With `command`: what it does, in the person's words.
    #[serde(default)]
    summary: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Note {
    text: String,
}

pub(super) async fn call(
    crew: &Arc<Crew>,
    task: &str,
    name: &str,
    arguments: Value,
) -> Result<Value, String> {
    let answered = match name {
        "ask" => {
            let ask: Ask =
                serde_json::from_value(arguments).map_err(|error| invalid_arguments(&error))?;
            let to = ask.to.unwrap_or(CrewQuestionTo::Lead);
            let command = ask.command.map(|command| (command, ask.summary));
            crew.take_question(task, &ask.question, ask.options, to, None, command)
                .await
        }
        "report" => {
            let report: card::Report =
                serde_json::from_value(arguments).map_err(|error| invalid_arguments(&error))?;
            crew.take_tool_report(task, report).await
        }
        "board" => {
            let board: super::board_words::BoardArgs =
                serde_json::from_value(arguments).map_err(|error| invalid_arguments(&error))?;
            super::member_board::call(crew, task, board).await
        }
        "wait" => {
            let wait: WaitArgs =
                serde_json::from_value(arguments).map_err(|error| invalid_arguments(&error))?;
            crew.member_wait(task, wait).await
        }
        "job" => {
            let job: JobArgs =
                serde_json::from_value(arguments).map_err(|error| invalid_arguments(&error))?;
            crew.member_job(task, job).await
        }
        "machines" => match crew.task_view(task).await {
            Ok(view) => crew.machines_tool(&view.project).await,
            Err(error) => Err(error),
        },
        "note" => {
            let note: Note =
                serde_json::from_value(arguments).map_err(|error| invalid_arguments(&error))?;
            crew.take_note(task, &note.text).await
        }
        _ => return Err(unknown_tool(name)),
    };
    answered.map_err(|error| error.message)
}

/// A report as the person reads it: the files it named, without 駕駛員's heading over them.
pub(crate) fn for_person(report: String) -> String {
    let Some((text, files)) = report.rsplit_once(card::FILES) else {
        return report;
    };
    if files.is_empty() || !files.lines().all(|file| file.starts_with("- ")) {
        return report;
    }
    format!("{text}\n\n{files}")
}

impl Crew {
    /// The member asks; the task waits for the answer. `kind`: what its program itself waits
    /// for. With `command` and its summary, whether it may run it: one approved until the task
    /// closes, a script approved in the goal as it is now, or one a rule covers is approved at
    /// once.
    pub(in crate::crew) async fn take_question(
        self: &Arc<Self>,
        id: &str,
        question: &str,
        options: Vec<String>,
        to: CrewQuestionTo,
        kind: Option<CrewQuestionKind>,
        command: Option<(String, Option<String>)>,
    ) -> Result<Value, ApiError> {
        let text = validate::text("question", question, MAX_CREW_MESSAGE_BYTES)?;
        if text.is_empty() {
            return Err(invalid("question", "empty", "the question is empty"));
        }
        if options.len() > MAX_OPTIONS {
            return Err(invalid(
                "options",
                "too_many",
                format!("at most {MAX_OPTIONS} options"),
            ));
        }
        let options = options
            .iter()
            .map(|option| validate::line("options", option, 200))
            .collect::<Result<Vec<_>, _>>()?;
        let (command, summary) = match command {
            Some((command, summary)) => (
                Some(checked_command(&command)?),
                summary
                    .as_deref()
                    .map(checked_summary)
                    .transpose()?
                    .flatten(),
            ),
            None => (None, None),
        };
        let mut seen = None;
        if let Some(command) = &command {
            let checked = self.check_command(id, command, to).await;
            if let Some(allowed) = checked.allowed {
                let approval = match allowed {
                    Allowed::Task(by) => self.approved_again(id, command, by, Held::Task).await?,
                    Allowed::Script(by) => {
                        self.approved_again(id, command, by, Held::Script).await?
                    }
                    Allowed::Rule(rule) => self.approved_by_rule(id, command, &rule).await?,
                };
                return Ok(json!({
                    "asked": false,
                    "approved": approval,
                    "next": "Run it now, as approved; then go on. Do not end your turn for it.",
                }));
            }
            seen = checked.script;
        }
        let (script, told) = match &seen {
            Some(seen) => {
                let goal = self
                    .edit(id, |task| task.goal.clone())
                    .ok_or_else(|| task_not_found(id))?;
                let (script, told) = self.keep_script(&goal, seen).await;
                (Some(script), Some(told))
            }
            None => (None, None),
        };
        let lacks_summary = command.is_some() && summary.is_none();
        let is_once_only = command
            .as_deref()
            .is_some_and(|command| held_always(command, script.as_ref()) == Held::Unchecked);
        let asked = CrewQuestion {
            id: crate::team::live::token("q"),
            text: text.clone(),
            options,
            to,
            at: Timestamp::now(),
            kind: command.as_ref().map(|_| CrewQuestionKind::Command).or(kind),
            command,
            summary,
            passed_on: None,
            reminded: None,
            script,
            is_once_only,
        };
        self.apply_with(id, Event::Ask(Box::new(asked)), |task| {
            task.live.reported = None;
            task.live.is_held_open = false;
        })
        .await?;
        self.note(
            id,
            CrewEventKind::Asked,
            Some(CrewSpeaker::Member),
            Some(text),
        )
        .await;
        self.tell_asked(id, told).await;
        self.lead_first(id).await;
        self.kick();
        if lacks_summary {
            return Ok(json!({
                "asked": true,
                "next": "End your turn now. The answer is your next message. Next time give \
                    summary with command: the person reads it first.",
            }));
        }
        Ok(json!({
            "asked": true,
            "next": "End your turn now. The answer is your next message.",
        }))
    }

    /// A report written in a turn's last words: with its report card when the fields it wrote
    /// pass the `report` tool's checks, else as words.
    pub(in crate::crew) async fn take_written_report(
        self: &Arc<Self>,
        id: &str,
        written: Written,
    ) -> Result<Value, ApiError> {
        let Written {
            outcome,
            text,
            fields,
        } = written;
        let Some(fields) = fields else {
            return self.take_report(id, outcome, None, &text, None).await;
        };
        let conclusion = fields.conclusion.clone();
        match card::read(card::Report::written(outcome, fields)) {
            Ok(read) => {
                self.take_report(id, read.outcome, Some(read.summary), &read.text, read.card)
                    .await
            }
            Err(_) => self.take_report(id, outcome, conclusion, &text, None).await,
        }
    }

    /// The `report` tool: its files checked, then taken.
    async fn take_tool_report(
        self: &Arc<Self>,
        id: &str,
        report: card::Report,
    ) -> Result<Value, ApiError> {
        let mut read = card::read(report)?;
        self.check_report_files(id, &mut read).await?;
        let answer = self
            .take_report(id, read.outcome, Some(read.summary), &read.text, read.card)
            .await?;
        Ok(super::report_board::with_board(self, id, answer).await)
    }

    /// The member reports; the task settles once nothing unread is left for it.
    pub(in crate::crew) async fn take_report(
        self: &Arc<Self>,
        id: &str,
        outcome: CrewOutcome,
        summary: Option<String>,
        report: &str,
        card: Option<CrewReportCard>,
    ) -> Result<Value, ApiError> {
        let report = bounded(report);
        if report.trim().is_empty() {
            return Err(invalid("summary", "empty", "say what you did"));
        }
        let summary = summary.unwrap_or_else(|| report.clone());
        let short = crate::team::stream::clean(&summary, MAX_SUMMARY_CHARS);
        let standing = card.as_ref().map(|card| card.standing);
        let waits = self
            .edit(id, |task| {
                if !matches!(
                    task.state,
                    CrewTaskState::Working | CrewTaskState::Asking | CrewTaskState::Done
                ) {
                    return None;
                }
                task.summary = Some(short.clone());
                task.standing = standing;
                task.live.is_nudged = false;
                let waits = task.blocks_settling();
                if waits {
                    task.live.reported = Some(Reported {
                        outcome,
                        is_news: true,
                    });
                }
                Some(waits)
            })
            .ok_or_else(|| task_not_found(id))?
            .ok_or_else(|| {
                ApiError::invalid_request("the task does not work now")
                    .with_param("reason", "not_now")
            })?;
        let (task, kept) = (id.to_owned(), report);
        let for_boss = card.as_ref().and_then(|card| card.for_boss.clone());
        let card = card.as_ref().map(to_json);
        self.store
            .call(move |store| {
                store.set_crew_task_report(&task, &kept)?;
                store.set_crew_task_card(&task, card.as_deref())
            })
            .await?;
        self.ask_from_report(id, for_boss.as_deref()).await;
        self.note(
            id,
            CrewEventKind::Reported,
            Some(CrewSpeaker::Member),
            Some(short),
        )
        .await;
        if waits {
            self.keep(id).await;
            return Ok(json!({
                "received": true,
                "next": "There are messages for you that you have not read: end your turn now, \
                    and they come as your next one. Report again only if they change anything.",
            }));
        }
        self.settle(id, outcome, true).await;
        Ok(json!({"received": true, "next": "End your turn now."}))
    }

    async fn take_note(self: &Arc<Self>, id: &str, text: &str) -> Result<Value, ApiError> {
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        let text = crate::team::stream::clean(&text, MAX_NOTE_CHARS);
        if text.is_empty() {
            return Err(invalid("text", "empty", "the note is empty"));
        }
        self.edit(id, |task| task.summary = Some(text.clone()))
            .ok_or_else(|| task_not_found(id))?;
        self.note(
            id,
            CrewEventKind::Note,
            Some(CrewSpeaker::Member),
            Some(text),
        )
        .await;
        self.keep(id).await;
        Ok(json!({"noted": true, "next": "Go on."}))
    }
}

/// A command a member asks to run, as it wrote it. Nothing in it may hide or reorder what the
/// person and the lead read before they approve it.
pub(in crate::crew) fn checked_command(command: &str) -> Result<String, ApiError> {
    let command = command.replace("\r\n", "\n");
    let command = validate::text("command", &command, MAX_CREW_COMMAND_CHARS * 4)?;
    if command.is_empty() || command.chars().count() > MAX_CREW_COMMAND_CHARS {
        return Err(invalid(
            "command",
            "invalid",
            format!("command is 1 to {MAX_CREW_COMMAND_CHARS} characters"),
        ));
    }
    if command.chars().any(is_unseen) {
        return Err(invalid(
            "command",
            "invalid",
            "command has characters that cannot be seen or that reorder the text: write it plainly",
        ));
    }
    Ok(command)
}

/// What a command does, in the member's words: none when it says nothing. Nothing in it may
/// hide or reorder what the person reads first.
fn checked_summary(summary: &str) -> Result<Option<String>, ApiError> {
    let summary = validate::text(
        "summary",
        &summary.replace("\r\n", "\n"),
        MAX_CREW_COMMAND_SUMMARY_CHARS * 4,
    )?;
    if summary.chars().count() > MAX_CREW_COMMAND_SUMMARY_CHARS {
        return Err(invalid(
            "summary",
            "too_long",
            format!("summary is at most {MAX_CREW_COMMAND_SUMMARY_CHARS} characters"),
        ));
    }
    if summary.chars().any(is_unseen) {
        return Err(invalid(
            "summary",
            "invalid",
            "summary has characters that cannot be seen or that reorder the text: write it plainly",
        ));
    }
    Ok((!summary.is_empty()).then_some(summary))
}

/// A carriage return, an invisible character or one that changes the direction of the text: what
/// the approval card marks, so nothing it would mark is ever asked. An emoji's presentation
/// selector (U+FE0F) is let through, as the card lets it through after an emoji.
fn is_unseen(character: char) -> bool {
    matches!(
        character,
        '\r' | '\u{ad}'
            | '\u{34f}'
            | '\u{600}'..='\u{605}'
            | '\u{61c}'
            | '\u{6dd}'
            | '\u{70f}'
            | '\u{890}'..='\u{891}'
            | '\u{8e2}'
            | '\u{17b4}'..='\u{17b5}'
            | '\u{180b}'..='\u{180f}'
            // Fillers and spaces that look like a plain space.
            | '\u{a0}' | '\u{1680}' | '\u{2000}'..='\u{200a}' | '\u{202f}' | '\u{205f}'
            | '\u{3000}' | '\u{2800}'
            | '\u{115f}' | '\u{1160}' | '\u{3164}' | '\u{ffa0}'
            | '\u{200b}'..='\u{200f}'
            | '\u{2028}'..='\u{202e}'
            | '\u{2060}'..='\u{206f}'
            | '\u{fe00}'..='\u{fe0e}'
            | '\u{feff}'
            | '\u{fff0}'..='\u{fffb}'
            | '\u{110bd}' | '\u{110cd}'
            | '\u{13430}'..='\u{1343f}'
            | '\u{1bca0}'..='\u{1bca3}'
            | '\u{1d173}'..='\u{1d17a}'
            | '\u{e0000}'..='\u{e0fff}'
            // Private use: it may show as anything, or as nothing.
            | '\u{e000}'..='\u{f8ff}'
            | '\u{f0000}'..='\u{ffffd}'
            | '\u{100000}'..='\u{10fffd}'
    )
}

/// The report kept: its start and its end when it is too long.
fn bounded(report: &str) -> String {
    let report = report.replace('\0', "");
    let count = report.chars().count();
    if count <= MAX_CREW_REPORT_CHARS {
        return report;
    }
    let marker = format!(
        "\n\n[… {} characters left out …]\n\n",
        count - MAX_CREW_REPORT_CHARS
    );
    let room = MAX_CREW_REPORT_CHARS - marker.chars().count() - 8;
    let head = room * 2 / 3;
    let tail = room - head;
    let mut cut: String = report.chars().take(head).collect();
    cut.push_str(&marker);
    cut.extend(report.chars().skip(count - tail));
    cut
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_is_read_as_it_would_run() {
        assert_eq!(checked_command(" a \r\n b \n").unwrap(), "a \n b");
        assert!(checked_command("git commit -m '修好了 ✨'").is_ok());
        for hidden in [
            "rm x\rls",
            "ls \u{202e}gpj.exe",
            "echo a\u{200b}b",
            "x\u{e0041}",
            "x\u{e0100}",
            "git push origin main\u{3164}",
            "a\u{206b}b",
            "rm -rf build\u{a0}/",
            "ls\u{2007}-la",
            "echo\u{3000}x",
            "a\u{34f}b",
            "a\u{fe00}b",
            "a\u{180b}b",
            "a\u{17b4}b",
            "a\u{2800}b",
            "a\u{1bca0}b",
            "a\u{e000}b",
            "a\u{202f}b",
        ] {
            assert!(checked_command(hidden).is_err(), "{hidden:?}");
        }
        assert!(checked_command("echo ❤\u{fe0f}").is_ok());
    }

    #[test]
    fn a_long_report_keeps_its_start_and_end() {
        let long = format!("start{}end", "x".repeat(MAX_CREW_REPORT_CHARS));
        let kept = bounded(&long);
        assert!(kept.chars().count() <= MAX_CREW_REPORT_CHARS);
        assert!(kept.starts_with("start") && kept.ends_with("end"));
        assert_eq!(bounded("short"), "short");
    }
}
