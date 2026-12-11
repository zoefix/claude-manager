//! The board as the store keeps it, and as cm-proto shows it.

use cm_proto::{
    CrewPassUp, CrewPost, CrewPostFact, CrewPostKind, CrewPostStage, CrewPostTo, CrewPoster,
    CrewPosterKind, CrewThread, CrewThreadState,
};
use cm_store::{CrewDeliveryRecord, CrewPostRecord, CrewThreadRecord};

use crate::crew::board::record::{from_json, from_word, json, word};

/// The recipient key of 駕駛員 and of the person; a task's is its id.
pub(super) const LEAD: &str = ":lead";
pub(super) const YOU: &str = ":you";

/// Who wrote a post, or whom it is for.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) enum Party {
    Task(String),
    Lead,
    You,
    System,
}

impl Party {
    pub(super) fn from_key(key: &str) -> Self {
        match key {
            LEAD => Self::Lead,
            YOU => Self::You,
            ":system" => Self::System,
            task => Self::Task(task.to_owned()),
        }
    }

    /// The author of a post as kept.
    pub(super) fn author_of(post: &CrewPostRecord) -> Self {
        match (post.author.as_str(), &post.author_task) {
            ("task", Some(task)) => Self::Task(task.clone()),
            ("lead", _) => Self::Lead,
            ("you", _) => Self::You,
            _ => Self::System,
        }
    }

    pub(super) fn author_word(&self) -> &'static str {
        match self {
            Self::Task(_) => "task",
            Self::Lead => "lead",
            Self::You => "you",
            Self::System => "system",
        }
    }

    pub(super) fn task(&self) -> Option<&str> {
        match self {
            Self::Task(task) => Some(task),
            _ => None,
        }
    }

    pub(super) fn is_member(&self) -> bool {
        matches!(self, Self::Task(_))
    }
}

pub(super) fn kind_of(post: &CrewPostRecord) -> CrewPostKind {
    from_word(&post.kind).unwrap_or(CrewPostKind::System)
}

pub(super) fn state_of(thread: &CrewThreadRecord) -> CrewThreadState {
    from_word(&thread.state).unwrap_or(CrewThreadState::Closed)
}

pub(super) fn stage_of(delivery: &CrewDeliveryRecord) -> CrewPostStage {
    from_word(&delivery.stage).unwrap_or(CrewPostStage::Withdrawn)
}

pub(super) fn paths_of(post: &CrewPostRecord) -> Vec<String> {
    from_json(&post.paths).unwrap_or_default()
}

pub(super) fn paths_json(paths: &[String]) -> String {
    json(&paths)
}

pub(super) fn stage_word(stage: CrewPostStage) -> String {
    word(&stage)
}

pub(super) fn set_state(thread: &mut CrewThreadRecord, state: CrewThreadState) {
    thread.state = word(&state);
}

pub(super) fn set_passed_up(thread: &mut CrewThreadRecord, why: Option<CrewPassUp>) {
    thread.passed_up = why.map(|why| word(&why));
}

/// A post as the app shows it, with how far it got to each recipient.
pub(super) fn post_view(post: &CrewPostRecord, deliveries: &[CrewDeliveryRecord]) -> CrewPost {
    let by = match Party::author_of(post) {
        Party::Task(task) => CrewPoster {
            kind: CrewPosterKind::Task,
            task: Some(task),
            member: post.author_member.clone(),
            name: post.author_name.clone(),
        },
        Party::Lead => poster(CrewPosterKind::Lead, post.author_name.clone()),
        Party::You => poster(CrewPosterKind::You, None),
        Party::System => poster(CrewPosterKind::System, None),
    };
    let to = deliveries
        .iter()
        .filter(|delivery| delivery.post == post.id)
        .map(|delivery| CrewPostTo {
            who: match Party::from_key(&delivery.recipient) {
                Party::Task(task) => CrewPoster {
                    kind: CrewPosterKind::Task,
                    task: Some(task),
                    member: None,
                    name: delivery.name.clone(),
                },
                Party::Lead => poster(CrewPosterKind::Lead, delivery.name.clone()),
                Party::You | Party::System => poster(CrewPosterKind::You, None),
            },
            stage: stage_of(delivery),
        })
        .collect();
    CrewPost {
        id: post.id.clone(),
        thread: post.thread.clone(),
        kind: kind_of(post),
        by,
        to,
        is_to_all: post.is_to_all,
        paths: paths_of(post),
        text: post.text.clone(),
        fact: post.fact.as_deref().and_then(from_json::<CrewPostFact>),
        at: post.created_at,
    }
}

fn poster(kind: CrewPosterKind, name: Option<String>) -> CrewPoster {
    CrewPoster {
        kind,
        task: None,
        member: None,
        name,
    }
}

/// A thread as the app shows it.
pub(super) fn thread_view(
    project: &str,
    thread: &CrewThreadRecord,
    posts: &[CrewPostRecord],
    deliveries: &[CrewDeliveryRecord],
    is_for_you: bool,
) -> CrewThread {
    CrewThread {
        id: thread.id.clone(),
        project: project.to_owned(),
        goal: thread.goal.clone(),
        kind: from_word(&thread.kind).unwrap_or(CrewPostKind::System),
        state: state_of(thread),
        passed_up: thread.passed_up.as_deref().and_then(from_word),
        is_for_you,
        can_wake: thread.can_wake.clone(),
        posts: posts
            .iter()
            .map(|post| post_view(post, deliveries))
            .collect(),
        at: thread.created_at,
        updated_at: thread.updated_at,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_recipient_key_names_its_party() {
        assert_eq!(Party::from_key("tabcde"), Party::Task("tabcde".into()));
        assert_eq!(Party::from_key(LEAD), Party::Lead);
        assert_eq!(Party::from_key(YOU), Party::You);
    }
}
