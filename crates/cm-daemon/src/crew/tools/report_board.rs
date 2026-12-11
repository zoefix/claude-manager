//! What `report` and `merge` add of the board (`docs/crew-board.md`〈等回覆〉,〈系統主動提醒〉):
//! questions a member still owes, goal-branch changes to its files it has not taken in, and the
//! warnings a merged task never read.

use std::sync::Arc;

use cm_proto::CrewPost;
use serde_json::{Value, json};

use super::board_words::post_row;
use super::lead_answers::Data;
use crate::crew::Crew;
use crate::crew::threads::ReportNotes;

/// Most of each list an answer names.
const MAX_LISTED: usize = 10;

/// `report`'s answer, with what the board still asks of the member.
pub(super) async fn with_board(crew: &Arc<Crew>, task: &str, answer: Value) -> Value {
    let notes = crew.report_notes(task).await;
    add_notes(answer, &notes)
}

fn add_notes(mut answer: Value, notes: &ReportNotes) -> Value {
    let Some(fields) = answer.as_object_mut() else {
        return answer;
    };
    if !notes.owed.is_empty() {
        let data = Data::new();
        let owed: Vec<Value> = notes
            .owed
            .iter()
            .take(MAX_LISTED)
            .map(|owed| {
                json!({
                    "thread": owed.thread,
                    "from": owed.from_name,
                    "question": data.mark(&owed.text),
                })
            })
            .collect();
        fields.insert(
            "unanswered".into(),
            json!(format!(
                "{} question(s) on the board wait for your answer",
                notes.owed.len()
            )),
        );
        fields.insert("questions".into(), Value::Array(owed));
        // The report stands; what is left of this turn answers them, and only then does it end.
        let unread = fields
            .get("next")
            .and_then(Value::as_str)
            .is_some_and(|next| next.contains("have not read"));
        let next = if unread {
            "Answer each question above now with board (op post, kind answer, its thread); then \
             end your turn, and the messages you have not read come as your next one."
        } else {
            "Answer each question above now with board (op post, kind answer, its thread); then \
             end your turn."
        };
        fields.insert("next".into(), json!(next));
    }
    if !notes.behind.is_empty() {
        let files: Vec<&String> = notes.behind.iter().take(MAX_LISTED).collect();
        fields.insert(
            "goal_branch".into(),
            json!(format!(
                "the goal's branch changed files you changed too since you started, and your branch has not taken them in: merge the goal's branch into yours and check them ({})",
                files.iter().map(|file| file.as_str()).collect::<Vec<_>>().join(", ")
            )),
        );
    }
    answer
}

/// `merge`'s words on a merged task's warnings and Claude Manager's own posts it never read.
pub(super) fn unread_warnings(task: &str, warnings: &[CrewPost]) -> Option<Value> {
    if warnings.is_empty() {
        return None;
    }
    let data = Data::new();
    let rows: Vec<Value> = warnings
        .iter()
        .take(MAX_LISTED)
        .map(|post| post_row(post, &data))
        .collect();
    Some(json!({
        "task": task,
        "unread": format!("{} warning(s) to it were never read; look whether they matter for what was merged", warnings.len()),
        "warnings": rows,
    }))
}

#[cfg(test)]
mod tests {
    use crate::crew::threads::Owed;

    use super::*;

    #[test]
    fn a_report_says_what_it_owes_and_what_it_has_not_taken_in() {
        let notes = ReportNotes {
            owed: vec![Owed {
                post: "p1".into(),
                thread: "h1".into(),
                from_name: "前端".into(),
                text: "401 或 403？".into(),
            }],
            behind: vec!["src/auth/limits.rs".into()],
        };
        let answer = add_notes(
            json!({"received": true, "next": "End your turn now."}),
            &notes,
        );
        assert_eq!(answer["questions"][0]["from"], "前端");
        assert!(
            answer["unanswered"]
                .as_str()
                .unwrap()
                .starts_with("1 question")
        );
        assert!(
            answer["goal_branch"]
                .as_str()
                .unwrap()
                .contains("src/auth/limits.rs")
        );
        let next = answer["next"].as_str().unwrap();
        assert!(
            next.starts_with("Answer each question above now") && next.ends_with("end your turn."),
            "{next}"
        );
        let waits = add_notes(
            json!({"received": true, "next": "There are messages for you that you have not read: end your turn now."}),
            &notes,
        );
        assert!(
            waits["next"]
                .as_str()
                .unwrap()
                .ends_with("the messages you have not read come as your next one."),
            "{waits}"
        );
        let quiet = add_notes(json!({"received": true}), &ReportNotes::default());
        assert_eq!(quiet, json!({"received": true}));
    }
}
