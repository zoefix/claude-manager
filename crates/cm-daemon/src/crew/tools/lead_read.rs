//! `read` of several tasks at once: each one's row, what its report came to, and the end of what
//! its member said last; a `read` of one has the rest.

use cm_proto::{ApiError, CrewReportCard, CrewTask};
use serde_json::{Value, json};

use super::lead::Lead;
use super::lead_answers::{self as answers, Data};
use super::lead_args::{OneTask, Targets};
use crate::crew::directory::validate::invalid;
use crate::team::stream::clean;

/// Most tasks one `read` takes.
pub(super) const MAX_READ: usize = 10;
/// Of what a member said last, a short read keeps the end.
const MAX_WORDS_CHARS: usize = 600;

impl Lead<'_> {
    /// `read`: one task whole, or up to [`MAX_READ`] short.
    pub(super) async fn read_any(&self, targets: Targets) -> Result<Value, ApiError> {
        match (targets.task, targets.tasks) {
            (Some(task), None) => self.read(OneTask { task }).await,
            (None, Some(tasks)) if !tasks.is_empty() && tasks.len() <= MAX_READ => {
                self.read_short(tasks).await
            }
            _ => Err(invalid(
                "task",
                "one_of",
                format!("give task, or tasks with 1 to {MAX_READ} ids"),
            )),
        }
    }

    async fn read_short(&self, ids: Vec<String>) -> Result<Value, ApiError> {
        let data = Data::new();
        let mut rows = Vec::with_capacity(ids.len());
        let mut read = Vec::with_capacity(ids.len());
        for id in ids {
            let task = match self.own(&id).await {
                Ok(task) => task,
                Err(error) => {
                    rows.push(json!({"id": clean(&id, 20), "error": error.message}));
                    continue;
                }
            };
            let card = self.crew.report_card(&task.id).await.ok().flatten();
            let words = self.said_last(&task).await;
            rows.push(short(&task, card.as_ref(), &words, &data));
            read.push(task);
        }
        Ok(json!({
            "tasks": rows,
            "about_text": answers::ABOUT_DATA,
            "next": answers::after_list(&read),
        }))
    }

    /// What its member said at the end of its latest turn, or of its transcript's last page.
    async fn said_last(&self, task: &CrewTask) -> String {
        let kept = self
            .crew
            .edit(&task.id, |found| found.live.last_words.clone())
            .flatten();
        match kept {
            Some(words) => words,
            None if task.has_transcript => self
                .crew
                .recent_words(&task.id, &task.project)
                .await
                .join("\n"),
            None => String::new(),
        }
    }
}

/// A task as a read of several has it: its row, its report's conclusion where the row's summary
/// is not that, what the report says to the pilot, and the end of its member's last words.
fn short(task: &CrewTask, card: Option<&CrewReportCard>, words: &str, data: &Data) -> Value {
    let mut row = answers::row_in(task, data);
    let conclusion = card
        .map(|card| card.conclusion.as_str())
        .filter(|conclusion| task.summary.as_deref() != Some(*conclusion));
    let for_lead = card.and_then(|card| card.for_lead.as_deref());
    let words = ending(words, MAX_WORDS_CHARS);
    if let Value::Object(fields) = &mut row {
        let told = [
            ("conclusion", conclusion),
            ("for_lead", for_lead),
            ("last_words", Some(words.as_str())),
        ];
        for (name, text) in told {
            if let Some(marked) = data.maybe(text) {
                fields.insert(name.into(), json!(marked));
            }
        }
    }
    row
}

/// The last `most` characters of `text`, marked as cut where they are.
fn ending(text: &str, most: usize) -> String {
    let text = text.trim();
    let count = text.chars().count();
    if count <= most {
        return text.to_owned();
    }
    let tail: String = text.chars().skip(count + 1 - most).collect();
    format!("…{tail}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_said_last_keeps_its_end() {
        assert_eq!(ending("  abc ", 5), "abc");
        assert_eq!(ending("abcdef", 4), "…def");
        assert_eq!(ending("長い話です", 3), "…です");
    }
}
