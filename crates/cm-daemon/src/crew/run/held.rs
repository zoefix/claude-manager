//! What holds a task's conversation in Claude Code's terminal, as its run says: the task shows
//! it, its question closes once the terminal frees up, and 駕駛員 hears of a hold that lasts,
//! once for each.

use std::sync::Arc;
use std::time::Duration;

use cm_model::Provider;
use cm_proto::{ApiError, CrewQuestion, CrewQuestionKind, CrewTask};
use tokio::sync::oneshot;

use crate::crew::Crew;
use crate::crew::directory::validate::invalid;
use crate::crew::engine::{CLOSE_MENU, Input, MenuClosing, TerminalHold};

/// 駕駛員 hears of a terminal that has held a conversation this long.
pub(in crate::crew) const TELL_AFTER: Duration = Duration::from_secs(90);
/// How long a run may take to close a menu.
const CLOSE_WAIT: Duration = Duration::from_secs(10);
const MENU_ONLY: &str = "a menu of Claude Code's own holds its terminal, and words do not reach it: answer \"close the menu\" to close it with Esc, which picks nothing";
const PERSON_ONLY: &str = "only the person can answer this, where Claude Code shows it (its terminal, or the card in its conversation)";
/// The same of a member that is an account's Codex, which has no terminal.
const PERSON_ONLY_CODEX: &str =
    "only the person can answer this, on the card in its conversation, where Codex asks it";

/// A question for a menu of Claude Code's own that holds the task's terminal.
pub(in crate::crew) fn is_menu(question: &CrewQuestion) -> bool {
    question.kind == Some(CrewQuestionKind::Terminal)
        && question.options.iter().any(|option| option == CLOSE_MENU)
}

pub(in crate::crew) fn is_close_menu(answer: &str) -> bool {
    answer
        .trim()
        .trim_matches(['"', '“', '”', '.'])
        .eq_ignore_ascii_case(CLOSE_MENU)
}

fn menu_gone() -> Result<CrewTask, ApiError> {
    Err(invalid(
        "answer",
        "menu_gone",
        "no menu holds its terminal any more",
    ))
}

impl Crew {
    pub(super) async fn held(self: &Arc<Self>, id: &str, hold: Option<TerminalHold>) {
        let since = hold.as_ref().map(|hold| hold.since);
        let found = self.edit(id, |task| {
            let was = task.live.held.as_ref().map(|held| held.since);
            task.live.held = hold;
            let is_terminal = task
                .question
                .as_ref()
                .is_some_and(|question| question.kind == Some(CrewQuestionKind::Terminal));
            (since.filter(|since| was != Some(*since)), is_terminal)
        });
        let Some((began, is_terminal)) = found else {
            return;
        };
        self.publish_task(id);
        if since.is_none() && is_terminal {
            // Freed by the person there, or by Esc: it goes on.
            self.answered_there(id).await;
        }
        if let Some(since) = began {
            let crew = Arc::clone(self);
            let id = id.to_owned();
            tokio::spawn(async move {
                tokio::time::sleep(TELL_AFTER).await;
                crew.tell_held(&id, since).await;
            });
        }
    }

    /// An answer to what only its program's terminal or card takes, while the task's run is
    /// there: Esc for a menu of Claude Code's own, and words for nothing. `None`: it is answered
    /// as any question, its words going to the task.
    pub(in crate::crew) async fn answer_held(
        &self,
        id: &str,
        question: &CrewQuestion,
        answer: &str,
    ) -> Option<Result<CrewTask, ApiError>> {
        let is_prompt = question
            .kind
            .is_some_and(CrewQuestionKind::is_answered_there);
        if !is_prompt {
            return None;
        }
        let is_menu = is_menu(question);
        let is_closing = is_menu && is_close_menu(answer);
        let running = self.edit(id, |task| {
            let provider = task.worker.provider();
            task.usable_run().map(|_| provider)
        });
        let Some(provider) = running.flatten() else {
            // Its terminal went with its run, and a menu in it too.
            return is_closing.then(menu_gone);
        };
        if !is_closing {
            let why = match provider {
                _ if is_menu => MENU_ONLY,
                Some(Provider::Codex) => PERSON_ONLY_CODEX,
                Some(Provider::Claude) | None => PERSON_ONLY,
            };
            return Some(Err(invalid("answer", "in_terminal", why)));
        }
        Some(match self.close_menu(id).await {
            MenuClosing::Closed => self.task_view(id).await,
            MenuClosing::AnswerThere => Err(invalid("answer", "in_terminal", PERSON_ONLY)),
            MenuClosing::Gone => menu_gone(),
            MenuClosing::Failed => Err(invalid(
                "answer",
                "in_terminal",
                "the menu could not be closed now; the person can close it in its terminal",
            )),
        })
    }

    /// Has the task's run close the menu of Claude Code's own that holds its terminal.
    pub(in crate::crew) async fn close_menu(&self, id: &str) -> MenuClosing {
        let input = self
            .edit(id, |task| task.usable_run().map(|run| run.input.clone()))
            .flatten();
        let Some(input) = input else {
            return MenuClosing::Gone;
        };
        let (reply, closing) = oneshot::channel();
        if input.send(Input::CloseMenu(reply)).await.is_err() {
            return MenuClosing::Gone;
        }
        match tokio::time::timeout(CLOSE_WAIT, closing).await {
            Ok(Ok(closing)) => closing,
            // A run with no terminal of Claude Code's.
            Ok(Err(_)) => MenuClosing::Gone,
            Err(_) => MenuClosing::Failed,
        }
    }
}
