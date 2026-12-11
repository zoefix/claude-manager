//! What a member is told of the board besides its digest (〈成員知道的事〉): its own scope, its
//! teammates, the goal's decisions, what finished predecessors leave it; and what `report` and
//! `merge` answer of the board.

use cm_proto::{ApiError, CrewBoardMode, CrewPost, CrewPostKind, CrewReportCard, CrewTaskState};
use cm_store::CrewPathKind;

use super::record::{kind_of, post_view};
use super::text::{neutral, one_line};
use super::{Handoff, MAX_DECISIONS_BYTES, MAX_TEAMMATES_BYTES, Owed, ReportNotes, Teammate};
use crate::crew::Crew;
use crate::crew::board::record::{from_json, word};
use crate::crew::persist::task_not_found;

/// Files a handoff names at most.
const MAX_HANDOFF_FILES: usize = 20;
/// Warnings of a predecessor a handoff gives at most.
const MAX_HANDOFF_WARNINGS: usize = 10;
const MAX_TITLE_CHARS: usize = 80;
/// Owed questions a report's answer lists at most.
const MAX_OWED: usize = 10;

impl Crew {
    pub(super) fn teammates(&self, task: &str) -> Result<Vec<Teammate>, ApiError> {
        let state = self.state();
        let found = state.tasks.get(task).ok_or_else(|| task_not_found(task))?;
        let mut mates: Vec<&crate::crew::board::Task> = state
            .tasks
            .values()
            .filter(|other| {
                other.goal == found.goal
                    && other.id != found.id
                    && other.state != CrewTaskState::Closed
                    && !other.is_read_only
            })
            .collect();
        mates.sort_by_key(|other| other.seq);
        Ok(mates
            .into_iter()
            .map(|other| Teammate {
                task: other.id.clone(),
                title: one_line(&other.title, MAX_TITLE_CHARS),
                card: one_line(&other.member_name, 60),
                state: word(&other.state),
                scope: other.scope.clone(),
                claims: state
                    .board
                    .claims
                    .get(&other.id)
                    .cloned()
                    .unwrap_or_default(),
            })
            .collect())
    }

    pub(super) fn teammates_words(&self, task: &str) -> String {
        let goal = self.state().tasks.get(task).map(|task| task.goal.clone());
        let is_on = goal.is_some_and(|goal| self.board_mode(&goal) != CrewBoardMode::Off);
        let Ok(mates) = self.teammates(task) else {
            return String::new();
        };
        if !is_on || mates.is_empty() {
            return String::new();
        }
        let mut text = String::new();
        let mut left = mates.len();
        for mate in &mates {
            let mut line = format!(
                "- {} “{}” ({}, {})",
                mate.task, mate.title, mate.card, mate.state
            );
            if !mate.scope.is_empty() {
                line.push_str(&format!("; scope {}", mate.scope.join(", ")));
            }
            if !mate.claims.is_empty() {
                line.push_str(&format!("; claims {}", mate.claims.join(", ")));
            }
            let line: String = line.chars().take(300).collect();
            let tail = format!("\n… and {} more: board op peers lists them", left);
            if text.len() + line.len() + 1 + tail.len() > MAX_TEAMMATES_BYTES {
                text.push_str(&tail);
                return text.trim_start().to_owned();
            }
            text.push('\n');
            text.push_str(&line);
            left -= 1;
        }
        text.trim_start().to_owned()
    }

    pub(super) fn decisions_words(&self, goal: &str) -> String {
        let decisions = self
            .state()
            .board
            .decisions
            .get(goal)
            .cloned()
            .unwrap_or_default();
        let mut text = String::new();
        for (index, decision) in decisions.iter().enumerate() {
            let words = neutral(&decision.text);
            let title: String = one_line(&words, MAX_TITLE_CHARS);
            let whole = format!("- {}", words.replace('\n', "\n  "));
            let short = format!("- {title}");
            let tail = format!(
                "\n… and {} more decisions: board op read with search gives them",
                decisions.len() - index
            );
            if text.len() + whole.len() + 1 + tail.len() <= MAX_DECISIONS_BYTES {
                text.push('\n');
                text.push_str(&whole);
            } else if text.len() + short.len() + 1 + tail.len() <= MAX_DECISIONS_BYTES {
                text.push('\n');
                text.push_str(&short);
            } else {
                text.push_str(&tail);
                break;
            }
        }
        text.trim_start().to_owned()
    }

    pub(super) async fn handoffs_of(&self, task: &str) -> Vec<Handoff> {
        let Some((depends_on, project)) = self
            .state()
            .tasks
            .get(task)
            .map(|task| (task.depends_on.clone(), task.project.clone()))
        else {
            return Vec::new();
        };
        let ignored = self.ignored_in(&project);
        let mut handoffs = Vec::new();
        for before in depends_on {
            let open = self.state().tasks.get(&before).cloned();
            let found = match open {
                Some(found) => Some(found),
                None => self.closed_task(&before).await.ok(),
            };
            let Some(found) = found else {
                continue;
            };
            if !matches!(found.state, CrewTaskState::Done | CrewTaskState::Closed) {
                continue;
            }
            let wanted = before.clone();
            let kept = self
                .store
                .call(move |store| {
                    Ok((
                        store.crew_task_card(&wanted)?,
                        store.crew_task_paths_of(&wanted, CrewPathKind::Changed)?,
                        store.crew_task_posts_since(&wanted, jiff::Timestamp::UNIX_EPOCH)?,
                    ))
                })
                .await;
            let Ok((card, changed, posts)) = kept else {
                continue;
            };
            let conclusion = card
                .as_deref()
                .and_then(from_json::<CrewReportCard>)
                .map(|card| card.conclusion)
                .or(found.summary.clone())
                .map(|text| neutral(&text));
            let files: Vec<String> = changed
                .into_iter()
                .filter(|path| !ignored.is_ignored(path))
                .collect();
            let more_files = files.len().saturating_sub(MAX_HANDOFF_FILES);
            let warnings = posts
                .iter()
                .filter(|post| kind_of(post) == CrewPostKind::Warning)
                .rev()
                .take(MAX_HANDOFF_WARNINGS)
                .map(|post| neutral(&post.text))
                .collect();
            handoffs.push(Handoff {
                task: found.id.clone(),
                title: one_line(&found.title, MAX_TITLE_CHARS),
                card: one_line(&found.member_name, 60),
                conclusion,
                files: files.into_iter().take(MAX_HANDOFF_FILES).collect(),
                more_files,
                warnings,
            });
        }
        handoffs
    }

    pub(super) async fn notes_for_report(&self, task: &str) -> ReportNotes {
        let wanted = task.to_owned();
        let owed = self
            .store
            .call(move |store| store.crew_owed_questions(&wanted))
            .await
            .unwrap_or_default();
        ReportNotes {
            owed: owed
                .iter()
                .take(MAX_OWED)
                .map(|post| Owed {
                    post: post.id.clone(),
                    thread: post.thread.clone(),
                    from_name: super::text::author_name(post),
                    text: neutral(&post.text),
                })
                .collect(),
            behind: self.behind_files(task).await,
        }
    }

    pub(super) async fn warnings_unread(&self, task: &str) -> Vec<CrewPost> {
        let wanted = task.to_owned();
        self.store
            .call(move |store| store.crew_unread_warnings(&wanted))
            .await
            .unwrap_or_default()
            .iter()
            .map(|post| {
                let mut view = post_view(post, &[]);
                view.text = neutral(&view.text);
                view
            })
            .collect()
    }
}
