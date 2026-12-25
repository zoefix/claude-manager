//! An account's list as the computer's sidebar shows it, made from what it is made of with the
//! sidebar's own rules (`cm_remote::api::list_rules`): what each conversation is called, what
//! hangs under what, which are pinned, the projects in their order, and what each runs. Pure.

use std::collections::{HashMap, HashSet};

use cm_chat_proto::{ChatListEntry, ChatRef, ConversationState, InstanceId};
use cm_proto::{ConversationIndexSource, ConversationStart, IndexedConversation};
use cm_remote::api::list_rules::{
    TitlePlace, TitleSources, TitleWords, Tree, TreeChat, TreeProject, build_tree, project_key,
    row_title,
};
use cm_remote::api::{
    ListChat, ListOrigin, ListProject, ListSource, ListSummary, ListTitleFrom, limits,
};
use cm_remote::fit_text;
use sha2::{Digest, Sha256};

use super::ListParts;
use super::projects::{Inputs, Projects, projects};
use super::tasks::tasks_of;

/// Bytes of a title once cleaned: two hundred characters of any script, with room.
pub(super) const TITLE_BYTES: usize = 1024;
/// Bytes of a project's id a hash keeps.
const ID_BYTES: usize = 12;

/// How a phone asked for the list.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Asked {
    pub(crate) account: InstanceId,
    pub(crate) background: bool,
    pub(crate) words: TitleWords<'static>,
}

/// The list as built, before revisions are given; the feed gives them.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Built {
    pub(crate) account: InstanceId,
    pub(crate) background: bool,
    pub(crate) revision: u64,
    pub(crate) summary: ListSummary,
    /// Those the sidebar lists under 專案, in the computer's order; then, with no conversations of
    /// their own, those only pinned rows or rows under another project's are in.
    pub(crate) projects: Vec<ListProject>,
    pub(crate) rows: Vec<ListChat>,
    pub(crate) by_session: HashMap<String, usize>,
    /// Pinned top-level rows, in order.
    pub(crate) pinned: Vec<usize>,
    /// Each project's top-level rows, newest first, by project id.
    pub(crate) roots: HashMap<String, Vec<usize>>,
    /// Each row's sub-sessions, in the order they started.
    pub(crate) children: Vec<Vec<usize>>,
    /// Never sent but through `list.path`: each project's folder, each conversation's.
    pub(crate) project_paths: HashMap<String, String>,
    pub(crate) cwds: HashMap<String, String>,
}

impl Built {
    /// `row` and everything under it, depth first.
    pub(crate) fn subtree(&self, row: usize) -> Vec<usize> {
        let mut order = Vec::new();
        let mut stack = vec![row];
        while let Some(at) = stack.pop() {
            order.push(at);
            stack.extend(self.children[at].iter().rev());
        }
        order
    }

    pub(crate) fn project(&self, id: &str) -> Option<&ListProject> {
        self.projects.iter().find(|project| project.id == id)
    }

    pub(crate) fn row(&self, session: &str) -> Option<&ListChat> {
        self.by_session
            .get(session)
            .and_then(|at| self.rows.get(*at))
    }

    /// The projects the sidebar lists under 專案, in order: the ones the person arranges.
    pub(crate) fn listed(&self) -> impl Iterator<Item = &ListProject> {
        self.projects
            .iter()
            .filter(|project| project.conversations > 0)
    }

    /// The listed projects' paths, in order, for arranging them.
    pub(crate) fn ordered_paths(&self) -> Vec<String> {
        self.listed()
            .filter_map(|project| self.project_paths.get(&project.id).cloned())
            .collect()
    }
}

/// The id a project goes by: it says nothing of its path.
pub(crate) fn project_id(key: &str) -> String {
    let mut hash = Sha256::new();
    hash.update(b"cm list project v1\0");
    hash.update(key.as_bytes());
    let digest = hash.finalize();
    digest[..ID_BYTES]
        .iter()
        .fold("j".to_owned(), |mut id, byte| {
            id.push_str(&format!("{byte:02x}"));
            id
        })
}

pub(super) fn non_empty(text: Option<&str>) -> Option<&str> {
    text.filter(|text| !text.is_empty())
}

/// Whether `path` is one of the accounts' own folders (「這臺電腦」); a folder in one goes by its
/// own name.
pub(super) fn is_here(workspaces: &[String], path: &str) -> bool {
    let key = project_key(path);
    workspaces.iter().any(|folder| project_key(folder) == key)
}

/// What a conversation could be called, `custom` being the person's own name for it.
pub(super) fn sources_of<'a>(
    indexed: &'a IndexedConversation,
    custom: Option<&'a str>,
) -> TitleSources<'a> {
    TitleSources {
        custom: non_empty(custom),
        claude: non_empty(indexed.title.as_deref()).map(|title| (title, indexed.is_title_custom)),
        given: non_empty(indexed.given_title.as_deref()),
        said: indexed.prompt.as_deref(),
        was_pasted: indexed.is_paste_only,
    }
}

/// Where a conversation works, which names it while nothing else does.
pub(super) fn place_of(indexed: &IndexedConversation, is_here: bool) -> TitlePlace<'_> {
    match indexed.worktree.as_deref() {
        Some(worktree) => TitlePlace::Worktree(worktree),
        None if is_here => TitlePlace::ThisComputer,
        None => TitlePlace::Folder(&indexed.project),
    }
}

pub(super) fn name(text: &str) -> String {
    fit_text(text, limits::LIST_NAME_BYTES)
}

/// The start of a first message, for searching.
fn said(text: &str) -> String {
    let cut: String = text.chars().take(limits::LIST_SAID_CHARS).collect();
    fit_text(&cut, TITLE_BYTES)
}

fn source(source: ConversationIndexSource) -> ListSource {
    match source {
        ConversationIndexSource::Live => ListSource::Live,
        ConversationIndexSource::Saved => ListSource::Saved,
        ConversationIndexSource::Unknown => ListSource::Nothing,
    }
}

/// What a conversation's mark says: the daemon's word while it runs it, else whether Claude Code
/// has it open in the account's Linux.
fn state_of(live: Option<&ChatListEntry>, indexed: &IndexedConversation) -> ConversationState {
    match live {
        Some(entry) => entry.state,
        None if indexed.is_open => ConversationState::Idle,
        None => ConversationState::Finished,
    }
}

fn origin_of(indexed: &IndexedConversation, from_phone: &HashSet<String>) -> Option<ListOrigin> {
    if from_phone.contains(&indexed.session) {
        return Some(ListOrigin::Phone);
    }
    match &indexed.origin {
        None => None,
        Some(ConversationStart::Computer) => Some(ListOrigin::Computer),
        Some(ConversationStart::Account { instance }) => Some(ListOrigin::Account {
            account: InstanceId::from(instance.as_uuid()),
        }),
    }
}

/// The list `asked` for, from `parts`.
pub(crate) fn build(parts: &ListParts, asked: Asked) -> Built {
    let all = &parts.index.conversations;
    // As a tab holds one at the computer (`visibleConversations`), the daemon running one shows
    // it while the others that only ran in the background are left out.
    let held: HashSet<&str> = parts
        .live
        .iter()
        .map(|entry| entry.chat.session.as_str())
        .collect();
    let shown: Vec<&IndexedConversation> = all
        .iter()
        .filter(|conversation| {
            asked.background
                || !conversation.is_headless
                || held.contains(conversation.session.as_str())
        })
        .collect();
    let hidden_background = u32::try_from(all.len() - shown.len()).unwrap_or(u32::MAX);
    let chats: Vec<TreeChat<'_>> = shown
        .iter()
        .map(|conversation| TreeChat {
            session: &conversation.session,
            project: &conversation.project,
            parent: conversation.parent.as_deref(),
            created_at: conversation.created_at,
            updated_at: conversation.updated_at,
            is_new: parts.fresh.contains(&conversation.session),
        })
        .collect();
    let projects: Vec<TreeProject<'_>> = parts
        .index
        .projects
        .iter()
        .map(|project| TreeProject {
            path: &project.path,
            is_linux_only: project.is_linux_only,
            updated_at: project.updated_at,
        })
        .collect();
    let mut pins: HashMap<&str, usize> = HashMap::new();
    for label in parts.labels.iter().filter(|label| label.pinned) {
        let rank = pins.len();
        pins.entry(label.session.as_str()).or_insert(rank);
    }
    let tree = build_tree(&chats, &projects, &pins);
    assemble(parts, &shown, &tree, hidden_background, asked)
}

fn assemble(
    parts: &ListParts,
    shown: &[&IndexedConversation],
    tree: &Tree,
    hidden_background: u32,
    asked: Asked,
) -> Built {
    let labels: HashMap<&str, Option<&str>> = parts
        .labels
        .iter()
        .map(|label| (label.session.as_str(), label.title.as_deref()))
        .collect();
    let live: HashMap<&str, &ChatListEntry> = parts
        .live
        .iter()
        .map(|entry| (entry.chat.session.as_str(), entry))
        .collect();
    let linux_only: HashSet<String> = parts
        .index
        .projects
        .iter()
        .filter(|project| project.is_linux_only)
        .map(|project| project_key(&project.path))
        .collect();
    let pin_of: HashMap<usize, u32> = tree
        .pinned
        .iter()
        .enumerate()
        .map(|(rank, row)| (*row, u32::try_from(rank).unwrap_or(u32::MAX)))
        .collect();

    // Rows are numbered as the conversations were given; those the tree left out are skipped.
    let mut rows = Vec::new();
    let mut row_folders = Vec::new();
    let mut row_of: HashMap<usize, usize> = HashMap::new();
    let mut seen = HashSet::new();
    for (index, indexed) in shown.iter().enumerate() {
        if !seen.insert(indexed.session.as_str()) {
            continue;
        }
        row_of.insert(index, rows.len());
        row_folders.push((indexed.project.as_str(), indexed.updated_at));
        let key = project_key(&indexed.project);
        let custom = labels.get(indexed.session.as_str()).copied().flatten();
        let place = place_of(indexed, is_here(&parts.workspaces, &indexed.project));
        let title = row_title(&sources_of(indexed, custom), place, asked.words);
        let entry = live.get(indexed.session.as_str()).copied();
        let (tasks, more_tasks) = parts
            .tasks
            .get(&indexed.session)
            .map(|tasks| tasks_of(tasks))
            .unwrap_or_default();
        rows.push(ListChat {
            chat: ChatRef {
                instance: asked.account,
                session: indexed.session.clone(),
            },
            provider: cm_proto::provider::wire(indexed.provider),
            project: project_id(&key),
            parent: None,
            title: fit_text(&title.title, TITLE_BYTES),
            title_from: title.from,
            is_custom: title.is_custom,
            automatic: title
                .is_custom
                .then(|| fit_text(&title.automatic, TITLE_BYTES)),
            pin: pin_of.get(&index).copied(),
            created_at: indexed.created_at,
            updated_at: indexed.updated_at,
            state: state_of(entry, indexed),
            need: entry.and_then(|entry| entry.need.clone()),
            is_unseen: entry.is_some_and(|entry| entry.is_unseen),
            is_background: indexed.is_headless,
            is_linux_only: linux_only.contains(&key),
            worktree: indexed.worktree.as_deref().map(name),
            origin: origin_of(indexed, &parts.from_phone),
            said: indexed
                .prompt
                .as_deref()
                .filter(|_| title.from != ListTitleFrom::Said)
                .filter(|prompt| !prompt.is_empty())
                .map(said),
            tasks,
            more_tasks,
            rev: 0,
        });
    }
    for (index, parent) in tree.parent.iter().enumerate() {
        if let (Some(row), Some(parent)) = (row_of.get(&index), parent) {
            rows[*row].parent = Some(shown[*parent].session.clone());
        }
    }
    let mut children = vec![Vec::new(); rows.len()];
    for (index, list) in tree.children.iter().enumerate() {
        if let Some(row) = row_of.get(&index) {
            children[*row] = list
                .iter()
                .filter_map(|child| row_of.get(child).copied())
                .collect();
        }
    }

    let Projects {
        projects,
        roots,
        paths: project_paths,
    } = projects(&Inputs {
        parts,
        tree,
        row_of: &row_of,
        row_folders,
        is_here: &|path: &str| is_here(&parts.workspaces, path),
    });
    let by_session = rows
        .iter()
        .enumerate()
        .map(|(at, row)| (row.chat.session.clone(), at))
        .collect();
    let cwds = shown
        .iter()
        .map(|indexed| (indexed.session.clone(), indexed.cwd.clone()))
        .collect();
    Built {
        account: asked.account,
        background: asked.background,
        revision: 0,
        summary: ListSummary {
            source: source(parts.index.source),
            is_partial: parts.index.is_partial,
            is_arranged: parts.index.is_arranged,
            hidden_background,
            read_at: parts.index.read_at,
        },
        projects,
        pinned: tree
            .pinned
            .iter()
            .filter_map(|row| row_of.get(row).copied())
            .collect(),
        rows,
        by_session,
        roots,
        children,
        project_paths,
        cwds,
    }
}
