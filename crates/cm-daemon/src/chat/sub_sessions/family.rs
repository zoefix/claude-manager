//! Who is whose sub-session, among the conversations the service runs: a sub-session names the
//! session of the conversation it was started from (`RunnerStatus::parent`), which that
//! conversation's host holds now or held before a `/clear` (`chain`).

use std::sync::Arc;

use cm_chat::conversation::ItemText;
use cm_chat_proto::ItemTextQuery;

use super::model::MAX_ID_CHARS;
use crate::chat::runners::RunnerStatus;
use crate::chat::service::{ChatService, Live};

/// The whole of a reply read at most: a report keeps only its start and its end.
const MAX_REPLY_PAGES: usize = 16;
/// How many steps up a group is followed.
const MAX_HOPS: usize = 16;

/// The id Claude knows a sub-session by: the session it was started under, which its host keeps
/// after a `/clear` too.
pub(super) fn sub_session_id(status: &RunnerStatus) -> String {
    status.chain.first().unwrap_or(&status.chat).session.clone()
}

/// The sessions a conversation's host ran, the current one last.
fn sessions_of(status: &RunnerStatus) -> impl Iterator<Item = &str> {
    status
        .chain
        .iter()
        .chain(std::iter::once(&status.chat))
        .map(|chat| chat.session.as_str())
}

/// What a conversation goes by when Claude is told of it: its title, else its folder's name.
pub(super) fn title_of(live: &Live, status: &RunnerStatus) -> String {
    if !status.title.trim().is_empty() {
        return status.title.clone();
    }
    live.host
        .cwd
        .rsplit(['/', '\\'])
        .find(|part| !part.is_empty())
        .unwrap_or_default()
        .to_owned()
}

/// Every conversation the service runs for the account, with its status now, but a team's.
fn of_account(service: &ChatService, live: &Live) -> Vec<(Arc<Live>, RunnerStatus)> {
    service
        .lives()
        .into_iter()
        .filter(|other| other.host.instance == live.host.instance && !other.is_teams())
        .map(|other| {
            let status = other.runner.status().borrow().clone();
            (other, status)
        })
        .collect()
}

/// The sub-sessions of `parent`'s conversation, open in the service, oldest first.
pub(super) fn children(service: &ChatService, parent: &Live) -> Vec<(Arc<Live>, RunnerStatus)> {
    let own = parent.runner.status().borrow().clone();
    let sessions: Vec<&str> = sessions_of(&own).collect();
    let mut found: Vec<_> = of_account(service, parent)
        .into_iter()
        .filter(|(_, status)| {
            status
                .parent
                .as_deref()
                .is_some_and(|of| sessions.contains(&of))
        })
        .collect();
    found.sort_by_key(|(live, _)| live.host.created_at);
    found
}

/// The one of `children` Claude knows as `id`: by the session it was started under, else by the
/// one it is in now, or the stand-in it was told to have started as.
pub(super) fn find<'a>(
    children: &'a [(Arc<Live>, RunnerStatus)],
    id: &str,
) -> Option<&'a (Arc<Live>, RunnerStatus)> {
    let mut started = children.iter();
    let started = started.find(|(_, status)| sub_session_id(status) == id);
    started.or_else(|| {
        let mut now = children.iter();
        now.find(|(live, status)| {
            let stand_in = live.stand_in.as_ref();
            status.chat.session == id || stand_in.is_some_and(|chat| chat.session == id)
        })
    })
}

/// The sub-sessions open in the account, however they nest.
pub(super) fn of_account_sub_sessions(service: &ChatService, live: &Live) -> Vec<RunnerStatus> {
    of_account(service, live)
        .into_iter()
        .filter(|(_, status)| status.parent.is_some())
        .map(|(_, status)| status)
        .collect()
}

/// The conversation `session` is in now, among the account's.
fn holding(service: &ChatService, live: &Live, session: &str) -> Option<(Arc<Live>, RunnerStatus)> {
    of_account(service, live)
        .into_iter()
        .find(|(_, status)| sessions_of(status).any(|held| held == session))
}

/// The conversation a sub-session was started from, while the service runs it.
pub(super) fn parent_of(
    service: &ChatService,
    child: &Live,
    status: &RunnerStatus,
) -> Option<Arc<Live>> {
    holding(service, child, status.parent.as_deref()?).map(|(live, _)| live)
}

/// How deep `live` nests, itself counted: 1 for a conversation of the person's own.
pub(super) fn depth_of(service: &ChatService, live: &Live) -> usize {
    let mut depth = 1;
    let mut up = live.runner.status().borrow().parent.clone();
    let mut seen = Vec::new();
    while let Some(session) = up.take() {
        if seen.contains(&session) || depth > MAX_HOPS {
            break;
        }
        seen.push(session.clone());
        let Some((_, status)) = holding(service, live, &session) else {
            break;
        };
        depth += 1;
        up = status.parent;
    }
    depth
}

/// The session of the conversation at the top of `live`'s group: up its parents while the
/// service runs them, then as the account keeps its sub-sessions' links.
pub(super) async fn group_of(service: &ChatService, live: &Live) -> Option<String> {
    let status = live.runner.status().borrow().clone();
    let mut session = sub_session_id(&status);
    let mut up = status.parent.clone();
    let instance = live.host.instance;
    for _ in 0..MAX_HOPS {
        let Some(parent) = up.take() else {
            break;
        };
        if parent == session || !is_session_id(&parent) {
            break;
        }
        up = match holding(service, live, &parent) {
            Some((_, status)) => {
                session = sub_session_id(&status);
                status.parent
            }
            None => {
                session = parent.clone();
                service
                    .surroundings
                    .archive
                    .parent_of(instance, &parent)
                    .await
            }
        };
    }
    is_session_id(&session).then_some(session)
}

fn is_session_id(session: &str) -> bool {
    !session.is_empty()
        && session.len() <= MAX_ID_CHARS * 2
        && session
            .chars()
            .all(|char| char.is_ascii_alphanumeric() || char == '_' || char == '-')
}

/// The whole of Claude's words in item `item`, which the item holds only the start of.
pub(super) async fn whole_text(live: &Live, status: &RunnerStatus, item: &str) -> Option<String> {
    let mut text = String::new();
    let mut offset = 0;
    for _ in 0..MAX_REPLY_PAGES {
        let query = ItemTextQuery {
            chat: status.chat.clone(),
            item: item.to_owned(),
            offset,
        };
        let Ok(Some(ItemText::Page(page))) = live.runner.item_text(query).await else {
            return None;
        };
        text.push_str(&page.text);
        match page.next {
            Some(next) => offset = next,
            None => return Some(text),
        }
    }
    Some(text)
}
