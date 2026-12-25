//! Turns the conversations read for an account into its list: each placed in its project folder
//! (`Rules::place`), with who started it, the links the app keeps and whether Claude Code has it
//! open, and the folders in the person's order. Pure.

use std::collections::{HashMap, HashSet};

use cm_conversations::Rules;
use cm_model::InstanceId;
use cm_proto::{
    ConversationIndex, ConversationIndexSource, ConversationStart, IndexedConversation,
    IndexedProject, MAX_INDEXED_CONVERSATIONS,
};
use cm_store::ConversationLinkRecord;
use jiff::Timestamp;

use super::found::Found;

/// What an account's list is made of.
pub(super) struct Parts<'a> {
    pub(super) instance: InstanceId,
    pub(super) source: ConversationIndexSource,
    pub(super) found: Vec<Found>,
    pub(super) rules: &'a Rules,
    pub(super) links: &'a [ConversationLinkRecord],
    /// The person's order of project folders.
    pub(super) order: &'a [String],
    /// Sessions Claude Code has open in the account's Linux, or this computer's own.
    pub(super) open: &'a HashSet<String>,
    /// Which account started each library conversation that one did.
    pub(super) started: &'a HashMap<String, InstanceId>,
    pub(super) is_partial: bool,
    pub(super) read_at: Timestamp,
}

pub(super) fn assemble(parts: Parts<'_>) -> ConversationIndex {
    let Parts {
        instance,
        source,
        mut found,
        rules,
        links,
        order,
        open,
        started,
        mut is_partial,
        read_at,
    } = parts;
    found.sort_unstable_by(|first, second| {
        second
            .updated_at
            .cmp(&first.updated_at)
            .then_with(|| first.session.cmp(&second.session))
    });
    if found.len() > MAX_INDEXED_CONVERSATIONS {
        found.truncate(MAX_INDEXED_CONVERSATIONS);
        is_partial = true;
    }
    let links: HashMap<&str, &ConversationLinkRecord> = links
        .iter()
        .map(|link| (link.session.as_str(), link))
        .collect();
    let mut projects: HashMap<String, IndexedProject> = HashMap::new();
    let conversations: Vec<IndexedConversation> = found
        .into_iter()
        .map(|found| {
            let place = rules.place(&found.cwd);
            let project = projects
                .entry(place.project.clone())
                .or_insert_with(|| IndexedProject {
                    path: place.project.clone(),
                    is_linux_only: place.is_linux_only,
                    updated_at: found.updated_at,
                    conversations: 0,
                });
            project.updated_at = project.updated_at.max(found.updated_at);
            project.conversations = project.conversations.saturating_add(1);
            let link = links.get(found.session.as_str());
            let origin = found
                .is_library
                .then(|| match started.get(&found.session) {
                    Some(account) if *account == instance => None,
                    Some(account) => Some(ConversationStart::Account { instance: *account }),
                    None => Some(ConversationStart::Computer),
                })
                .flatten();
            IndexedConversation {
                is_open: open.contains(&found.session),
                parent: link.map(|link| link.parent.clone()),
                given_title: link.and_then(|link| link.title.clone()),
                session: found.session,
                provider: found.provider,
                project: place.project,
                cwd: place.cwd,
                worktree: place.worktree,
                title: found.title,
                is_title_custom: found.is_title_custom,
                prompt: found.prompt,
                is_paste_only: found.is_paste_only,
                is_headless: found.is_headless,
                created_at: found.created_at,
                updated_at: found.updated_at,
                origin,
            }
        })
        .collect();
    ConversationIndex {
        instance,
        source,
        projects: arranged(projects.into_values().collect(), order),
        conversations,
        is_arranged: !order.is_empty(),
        is_partial,
        read_at,
    }
}

/// The project folders the person has not placed yet, by their latest activity, then the ones
/// they placed, in their order. Placed folders without conversations are left out.
pub(super) fn arranged(projects: Vec<IndexedProject>, order: &[String]) -> Vec<IndexedProject> {
    let mut by_path: HashMap<String, IndexedProject> = projects
        .into_iter()
        .map(|project| (project.path.clone(), project))
        .collect();
    let placed: Vec<IndexedProject> = order
        .iter()
        .filter_map(|path| by_path.remove(path))
        .collect();
    let mut unplaced: Vec<IndexedProject> = by_path.into_values().collect();
    unplaced.sort_unstable_by(|first, second| {
        second
            .updated_at
            .cmp(&first.updated_at)
            .then_with(|| first.path.cmp(&second.path))
    });
    unplaced.extend(placed);
    unplaced
}

#[cfg(test)]
#[path = "assemble_tests.rs"]
mod tests;
