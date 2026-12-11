//! A member's report call (`docs/crew.md`): the old form (outcome, summary) still reads, and
//! the structured one is bounded and kept as the task's report card.

use cm_proto::{
    ApiError, CrewOutcome, CrewReportCard, CrewReviewComment, CrewStanding, CrewVerdict,
    MAX_CREW_COMMENT_CHARS, MAX_CREW_CONCLUSION_CHARS, MAX_CREW_EVIDENCE, MAX_CREW_EVIDENCE_CHARS,
    MAX_CREW_REPORT_LINE_CHARS, MAX_CREW_REVIEW_COMMENTS,
};
use jiff::Timestamp;
use serde::Deserialize;

use crate::crew::directory::validate::{self, invalid};
use crate::crew::run::report::Fields;

const MAX_FILES: usize = 100;
const MAX_FILE_CHARS: usize = 300;
/// Between a report's words and the files it named, for 駕駛員.
pub(super) const FILES: &str = "\n\nFiles:\n";

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Report {
    #[serde(default)]
    outcome: Option<CrewOutcome>,
    #[serde(default)]
    summary: Option<String>,
    #[serde(default)]
    report: Option<String>,
    #[serde(default)]
    files: Vec<String>,
    #[serde(default)]
    standing: Option<CrewStanding>,
    #[serde(default)]
    conclusion: Option<String>,
    #[serde(default)]
    evidence: Vec<String>,
    #[serde(default)]
    next_step: Option<String>,
    #[serde(default)]
    for_lead: Option<String>,
    #[serde(default)]
    for_boss: Option<String>,
    #[serde(default)]
    verdict: Option<CrewVerdict>,
    #[serde(default)]
    comments: Vec<CrewReviewComment>,
}

impl Report {
    /// The fields a member wrote out in its words rather than called the tool with.
    pub(super) fn written(outcome: CrewOutcome, fields: Fields) -> Self {
        Self {
            outcome: Some(outcome),
            summary: None,
            report: fields.report,
            files: Vec::new(),
            standing: fields.standing,
            conclusion: fields.conclusion,
            evidence: fields.evidence,
            next_step: fields.next_step,
            for_lead: fields.for_lead,
            for_boss: fields.for_boss,
            verdict: None,
            comments: Vec::new(),
        }
    }
}

/// What a report call comes to.
pub(super) struct Reading {
    pub(super) outcome: CrewOutcome,
    pub(super) summary: String,
    /// The report as kept.
    pub(super) text: String,
    /// With a conclusion.
    pub(super) card: Option<CrewReportCard>,
    /// The report without the files it named.
    body: String,
    pub(super) files: Vec<String>,
}

impl Reading {
    /// Names only `kept` of its files, and says `note` before them.
    pub(super) fn keep_files(&mut self, kept: Vec<String>, note: &str) {
        self.body = format!("{}\n\n{note}", self.body);
        self.text = listed(&self.body, &kept);
        if let Some(card) = &mut self.card {
            card.files.clone_from(&kept);
        }
        self.files = kept;
    }
}

pub(super) fn read(report: Report) -> Result<Reading, ApiError> {
    let conclusion = report
        .conclusion
        .as_deref()
        .map(|text| text.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|text| !text.is_empty());
    if let Some(text) = &conclusion
        && text.chars().count() > MAX_CREW_CONCLUSION_CHARS
    {
        return Err(invalid(
            "conclusion",
            "too_long",
            format!(
                "conclusion is longer than {MAX_CREW_CONCLUSION_CHARS} characters; put the rest in report"
            ),
        ));
    }
    let Some(summary) = report.summary.clone().or_else(|| conclusion.clone()) else {
        return Err(invalid(
            "conclusion",
            "empty",
            "say what came of it (conclusion)",
        ));
    };
    let outcome = report.outcome.unwrap_or(match report.standing {
        Some(CrewStanding::Failed) => CrewOutcome::Failed,
        _ => CrewOutcome::Succeeded,
    });
    let files: Vec<String> = report
        .files
        .iter()
        .take(MAX_FILES)
        .map(|file| crate::team::stream::clean(file, MAX_FILE_CHARS))
        .collect();
    let body = report
        .report
        .as_deref()
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .unwrap_or(&summary)
        .to_owned();
    let text = listed(&body, &files);
    let card = match conclusion {
        None => None,
        Some(conclusion) => Some(CrewReportCard {
            standing: report.standing.unwrap_or(match outcome {
                CrewOutcome::Succeeded => CrewStanding::Done,
                CrewOutcome::Failed => CrewStanding::Failed,
            }),
            conclusion,
            evidence: lines("evidence", &report.evidence)?,
            next_step: line("next_step", report.next_step.as_deref())?,
            for_lead: line("for_lead", report.for_lead.as_deref())?,
            for_boss: line("for_boss", report.for_boss.as_deref())?,
            verdict: report.verdict,
            comments: comments(report.comments)?,
            files: files.clone(),
            at: Timestamp::now(),
        }),
    };
    Ok(Reading {
        outcome,
        summary,
        text,
        card,
        body,
        files,
    })
}

/// The report as kept: its own text, else its summary, and the files it named.
fn listed(body: &str, files: &[String]) -> String {
    let mut text = body.to_owned();
    if !files.is_empty() {
        let files: Vec<String> = files.iter().map(|file| format!("- {file}")).collect();
        text.push_str(FILES);
        text.push_str(&files.join("\n"));
    }
    text
}

fn line(field: &str, text: Option<&str>) -> Result<Option<String>, ApiError> {
    let Some(text) = text.map(str::trim).filter(|text| !text.is_empty()) else {
        return Ok(None);
    };
    let text = validate::text(field, text, MAX_CREW_REPORT_LINE_CHARS * 4)?;
    if text.chars().count() > MAX_CREW_REPORT_LINE_CHARS {
        return Err(invalid(
            field,
            "too_long",
            format!("{field} is longer than {MAX_CREW_REPORT_LINE_CHARS} characters"),
        ));
    }
    Ok(Some(text))
}

fn lines(field: &str, texts: &[String]) -> Result<Vec<String>, ApiError> {
    if texts.len() > MAX_CREW_EVIDENCE {
        return Err(invalid(
            field,
            "too_many",
            format!("{field} holds at most {MAX_CREW_EVIDENCE}"),
        ));
    }
    let mut kept = Vec::with_capacity(texts.len());
    for text in texts {
        kept.extend(line(field, Some(text))?);
    }
    Ok(kept)
}

fn comments(comments: Vec<CrewReviewComment>) -> Result<Vec<CrewReviewComment>, ApiError> {
    if comments.len() > MAX_CREW_REVIEW_COMMENTS {
        return Err(invalid(
            "comments",
            "too_many",
            format!("comments holds at most {MAX_CREW_REVIEW_COMMENTS}"),
        ));
    }
    comments
        .into_iter()
        .map(|comment| {
            let file = validate::line("comments", &comment.file, MAX_CREW_REPORT_LINE_CHARS)?;
            let text = validate::text("comments", &comment.text, MAX_CREW_COMMENT_CHARS * 4)?;
            let test = comment
                .test
                .as_deref()
                .map(|test| validate::text("comments", test, MAX_CREW_COMMENT_CHARS * 4))
                .transpose()?
                .filter(|test| !test.is_empty());
            let too_long = [Some(&text), test.as_ref()]
                .into_iter()
                .flatten()
                .any(|words| words.chars().count() > MAX_CREW_COMMENT_CHARS);
            if text.is_empty() || too_long {
                return Err(invalid(
                    "comments",
                    "invalid",
                    format!("each comment says what to fix, in at most {MAX_CREW_COMMENT_CHARS} characters"),
                ));
            }
            let evidence = comment
                .evidence
                .as_deref()
                .map(|evidence| validate::text("comments", evidence, MAX_CREW_EVIDENCE_CHARS * 4))
                .transpose()?
                .filter(|evidence| !evidence.is_empty());
            if evidence
                .as_ref()
                .is_some_and(|evidence| evidence.chars().count() > MAX_CREW_EVIDENCE_CHARS)
            {
                return Err(invalid(
                    "comments",
                    "invalid",
                    format!("a comment's evidence is at most {MAX_CREW_EVIDENCE_CHARS} characters: keep the lines that show it"),
                ));
            }
            // Evidence goes to the author's conversation, maybe another account's.
            if let Some(evidence) = &evidence {
                validate::no_secret("comments", evidence).map_err(|mut refused| {
                    refused.message = "a comment's evidence has a line that looks like a key, \
                        token or password: leave that line out and report again"
                        .to_owned();
                    refused
                })?;
            }
            Ok(CrewReviewComment {
                file,
                line: comment.line,
                text,
                test,
                evidence,
                is_unproven: comment.is_unproven,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;
    use serde_json::{Value, json};

    use super::*;

    fn reading(arguments: Value) -> Result<Reading, ApiError> {
        read(serde_json::from_value(arguments).unwrap())
    }

    #[test]
    fn the_old_form_and_the_structured_one_both_read() {
        let old = reading(json!({"outcome": "failed", "summary": "No."})).unwrap();
        assert_eq!(old.outcome, CrewOutcome::Failed);
        assert_eq!((old.summary.as_str(), old.text.as_str()), ("No.", "No."));
        assert!(old.card.is_none());
        let new = reading(json!({
            "standing": "waiting_external",
            "conclusion": "Sent;\n waiting for review.",
            "files": ["a.rs"],
        }))
        .unwrap();
        assert_eq!(new.outcome, CrewOutcome::Succeeded);
        assert_eq!(new.summary, "Sent; waiting for review.");
        assert_eq!(new.text, "Sent; waiting for review.\n\nFiles:\n- a.rs");
        let card = new.card.unwrap();
        assert_eq!(card.standing, CrewStanding::WaitingExternal);
        assert_eq!(card.files, ["a.rs"]);
        let mut some = reading(json!({"conclusion": "Done.", "files": ["a", "/tmp/b"]})).unwrap();
        some.keep_files(vec!["a".into()], "(one left out)");
        assert_eq!(some.text, "Done.\n\n(one left out)\n\nFiles:\n- a");
        assert_eq!(some.card.unwrap().files, ["a"]);
        let long = "長".repeat(MAX_CREW_CONCLUSION_CHARS + 1);
        assert!(reading(json!({"conclusion": long})).is_err());
        assert!(reading(json!({"standing": "done"})).is_err());
    }

    #[test]
    fn written_fields_pass_the_tools_checks() {
        let fields = Fields {
            standing: Some(CrewStanding::Unverified),
            conclusion: Some("Fixed it.".into()),
            evidence: vec!["cargo test".into()],
            ..Fields::default()
        };
        let written = read(Report::written(CrewOutcome::Succeeded, fields.clone())).unwrap();
        assert_eq!(written.outcome, CrewOutcome::Succeeded);
        assert_eq!(
            (written.summary.as_str(), written.text.as_str()),
            ("Fixed it.", "Fixed it.")
        );
        let card = written.card.unwrap();
        assert_eq!(card.standing, CrewStanding::Unverified);
        assert_eq!(card.evidence, ["cargo test"]);
        let many = Fields {
            evidence: vec!["seen".into(); MAX_CREW_EVIDENCE + 1],
            ..fields
        };
        assert!(read(Report::written(CrewOutcome::Succeeded, many)).is_err());
    }

    #[test]
    fn a_comments_evidence_keeps_no_secret_and_says_which_line_to_leave_out() {
        let Err(refused) = reading(json!({
            "standing": "done", "conclusion": "Two problems.", "verdict": "fix_then_merge",
            "comments": [{
                "file": "src/a.rs", "text": "The token never expires.",
                "evidence": "cargo test auth\nexport API_KEY=abc123KEY-SECRET\nFAILED",
            }],
        })) else {
            panic!("a secret went into evidence");
        };
        assert_eq!(refused.param("reason"), Some("secret"));
        assert!(
            refused.message.starts_with("a comment's evidence"),
            "{}",
            refused.message
        );
    }
}
