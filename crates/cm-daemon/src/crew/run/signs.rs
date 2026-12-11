//! What a run says of itself besides its work: that it is still there, which tool it called
//! last, that it fell silent, what holds it for the person, and what its sandbox lets it do.

use std::sync::Arc;

use cm_proto::{CrewQuestionKind, CrewQuestionTo, CrewTaskState, CrewToolCall};
use jiff::Timestamp;

use crate::crew::Crew;
use crate::crew::news::News;

impl Crew {
    /// Something still comes from it.
    pub(super) fn heard_from(&self, id: &str) {
        let is_there = self.edit(id, |task| {
            task.live.last_output_at = Some(Timestamp::now());
        });
        if is_there.is_some() {
            self.publish_activity(id);
        }
    }

    /// Keeps the last tool call, for the task's row and for what a silence says.
    pub(super) fn called(&self, id: &str, text: &str) {
        self.edit(id, |task| {
            task.live.last_tool = Some(CrewToolCall {
                text: text.to_owned(),
                at: Timestamp::now(),
            });
        });
    }

    /// 駕駛員 hears of a silence once; the run goes on.
    pub(super) async fn fell_silent(self: &Arc<Self>, id: &str, minutes: u32) {
        let found = self
            .edit(id, |task| {
                (task.state == CrewTaskState::Working).then(|| {
                    let news = News::Silent {
                        task: task.id.clone(),
                        title: task.title.clone(),
                        member: task.member_name.clone(),
                        minutes,
                        last_tool: task.live.last_tool.as_ref().map(|call| call.text.clone()),
                    };
                    (task.goal.clone(), news)
                })
            })
            .flatten();
        if let Some((goal, news)) = found {
            self.tell(&goal, news, true).await;
        }
    }

    /// Claude Code asks the person in a way of its own and holds its turn until they answer
    /// there. The same wait said again keeps its question, which says what it shows now.
    pub(super) async fn needs_person(
        self: &Arc<Self>,
        id: &str,
        kind: CrewQuestionKind,
        text: &str,
        options: Vec<String>,
    ) {
        let text = crate::team::live::bound::text(text, cm_proto::MAX_CREW_MESSAGE_BYTES);
        let kept = self.edit(id, |task| {
            let is_open = task.state == CrewTaskState::Asking;
            let question = task
                .question
                .as_mut()
                .filter(|question| is_open && question.kind == Some(kind))?;
            let is_changed = question.text != text || question.options != options;
            question.text.clone_from(&text);
            question.options.clone_from(&options);
            task.live.is_held_open = true;
            Some(is_changed)
        });
        match kept.flatten() {
            Some(true) => {
                self.keep(id).await;
                return;
            }
            Some(false) => return,
            None => {}
        }
        if !self
            .asked_itself(id, &text, options, CrewQuestionTo::You, true)
            .await
        {
            return;
        }
        let is_set = self.edit(id, |task| {
            task.question
                .as_mut()
                .map(|question| question.kind = Some(kind))
        });
        if is_set.flatten().is_some() {
            self.keep(id).await;
        }
    }

    pub(super) fn restricted(&self, id: &str, is_restricted: bool) {
        let has_changed = self.edit(id, |task| {
            std::mem::replace(&mut task.live.is_restricted, is_restricted) != is_restricted
        });
        if has_changed == Some(true) {
            self.publish_task(id);
        }
    }
}
