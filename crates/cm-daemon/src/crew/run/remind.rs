//! What only the person answers where its program shows it (its terminal, a permission, a plan, a
//! question of Codex's), holding a task's conversation, reminds them after ten minutes and after
//! an hour unanswered, on this computer and on their phone (`docs/crew.md`〈終端機卡住〉). The
//! stage is kept with the question: each is told once, a restart included.

use std::collections::BTreeMap;

use cm_model::Provider;
use cm_proto::{
    CrewQuestion, CrewQuestionKind, CrewQuestionReminder, CrewTaskState, Event, Notice, NoticeCode,
};
use jiff::{SignedDuration, Timestamp};

use crate::crew::Crew;
use crate::crew::board::Task;
use crate::crew::board::record::word;

/// Minutes unanswered after which the person is reminded.
const STAGES: [u32; 2] = [10, 60];

/// The latest stage `question` came to by `now` that the person was not reminded of yet.
fn new_stage(question: &CrewQuestion, now: Timestamp) -> Option<u32> {
    let waited = now.duration_since(question.at);
    let stage = STAGES
        .into_iter()
        .rev()
        .find(|minutes| waited >= SignedDuration::from_mins(i64::from(*minutes)))?;
    let reminded = question.reminded.map(|reminded| reminded.minutes);
    (reminded < Some(stage)).then_some(stage)
}

/// The question that holds `task`'s conversation in what only the person answers.
fn held_question(task: &Task) -> Option<&CrewQuestion> {
    let is_held = task.state == CrewTaskState::Asking
        && task.live.is_held_open
        && task.usable_run().is_some();
    task.question.as_ref().filter(|question| {
        let kind = question.kind;
        is_held && kind.is_some_and(CrewQuestionKind::is_answered_there)
    })
}

impl Crew {
    /// Reminds the person of each such question that came to a new stage by `now`.
    pub(in crate::crew) async fn remind_held(&self, now: Timestamp) {
        let due: Vec<String> = self
            .state()
            .tasks
            .values()
            .filter(|task| held_question(task).is_some_and(|q| new_stage(q, now).is_some()))
            .map(|task| task.id.clone())
            .collect();
        for id in due {
            let reminded = self.edit(&id, |task| {
                let minutes = new_stage(held_question(task)?, now)?;
                let menu = task
                    .live
                    .held
                    .as_ref()
                    .and_then(|held| held.prompt.as_ref())
                    .map(|prompt| prompt.title.clone());
                let question = task.question.as_mut()?;
                question.reminded = Some(CrewQuestionReminder { minutes, at: now });
                Some((minutes, menu))
            });
            let Some((minutes, menu)) = reminded.flatten() else {
                continue;
            };
            self.keep(&id).await;
            self.tell_held_waits(&id, minutes, menu);
        }
    }

    fn tell_held_waits(&self, id: &str, minutes: u32, menu: Option<String>) {
        let Some(task) = self.open_view(id) else {
            return;
        };
        let Some(question) = task.question else {
            return;
        };
        let mut params = BTreeMap::from([
            ("minutes".to_owned(), minutes.to_string()),
            ("project".to_owned(), task.project),
            ("goal".to_owned(), task.goal),
            ("task".to_owned(), task.id),
            ("title".to_owned(), task.title),
            ("member".to_owned(), task.member_name),
            ("question".to_owned(), question.id),
            (
                "kind".to_owned(),
                question.kind.map(|kind| word(&kind)).unwrap_or_default(),
            ),
        ]);
        if let Some(menu) = menu {
            params.insert("menu".to_owned(), menu);
        }
        // It has no terminal to answer in.
        if task.worker.provider() == Some(Provider::Codex) {
            params.insert("place".to_owned(), "conversation".to_owned());
        }
        let mut notice = Notice::new(NoticeCode::CrewTerminalWaits, None);
        notice.params = params;
        self.events.publish(Event::Notice(notice));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked(at: Timestamp, reminded: Option<u32>) -> CrewQuestion {
        CrewQuestion {
            id: "q1".into(),
            text: "Claude Code waits in its terminal.".into(),
            options: Vec::new(),
            to: cm_proto::CrewQuestionTo::You,
            at,
            kind: Some(CrewQuestionKind::Terminal),
            command: None,
            summary: None,
            passed_on: None,
            reminded: reminded.map(|minutes| CrewQuestionReminder { minutes, at }),
            script: None,
            is_once_only: false,
        }
    }

    #[test]
    fn reminds_at_ten_minutes_and_at_an_hour_once_each() {
        let at: Timestamp = "2026-12-11T08:00:00Z".parse().unwrap();
        let after = |minutes: i64| at + SignedDuration::from_mins(minutes);
        assert_eq!(new_stage(&asked(at, None), after(9)), None);
        assert_eq!(new_stage(&asked(at, None), after(10)), Some(10));
        assert_eq!(new_stage(&asked(at, Some(10)), after(59)), None);
        assert_eq!(new_stage(&asked(at, Some(10)), after(60)), Some(60));
        assert_eq!(new_stage(&asked(at, Some(60)), after(600)), None);
        // Asked while Claude Manager was closed: only the latest stage is told.
        assert_eq!(new_stage(&asked(at, None), after(90)), Some(60));
    }
}
