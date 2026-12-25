//! Where a conversation works: in the tab's folder, in a worktree the relay opened for it before
//! it began, or, for one that is taken up or copied, wherever it was.

use cm_chat_proto::desktop::DesktopWorktreeBase;
use cm_chat_proto::{ChatItem, ItemBody, WorktreeChange};
use serde_json::Value;

use super::CodexConversation;
use crate::codex::CodexStart;
use crate::codex::wire::text;
use crate::conversation::items::Entry;

/// Where the app keeps the worktrees of a repository.
const WORKTREES: &str = "/.claude/worktrees/";

/// Every folder as Linux names it.
#[derive(Debug, Default)]
pub(super) struct Folder {
    /// Where the conversation begins, and goes on once its own is gone: the tab's, or the worktree
    /// that was opened for it.
    home: String,
    /// Where it works.
    now: String,
    /// Its home is such a worktree.
    is_chosen: bool,
    /// The relay says that the folder the server is about to name is not there.
    pub(super) is_gone: bool,
    /// The folder it worked in is gone: its turns name the one it goes on in.
    has_moved: bool,
    /// The name of the worktree that was, until the conversation's history stands.
    left: Option<String>,
}

impl Folder {
    pub(super) fn new(tabs: String) -> Self {
        Self {
            now: tabs.clone(),
            home: tabs,
            ..Self::default()
        }
    }

    pub(super) fn now(&self) -> &str {
        &self.now
    }

    pub(super) fn bytes(&self) -> usize {
        self.home.len() + self.now.len()
    }

    /// What the server is told as it opens the conversation. One it has already stays where it
    /// is, and so does a copy, unless a worktree was chosen for that: named any other folder, the
    /// server would move it there.
    pub(super) fn to_open(&self, start: &CodexStart) -> Option<&str> {
        let is_named = match start {
            CodexStart::New => true,
            CodexStart::Fork { .. } => self.is_chosen,
            CodexStart::Resume { .. } | CodexStart::Unheard { .. } => false,
        };
        is_named.then_some(self.home.as_str())
    }

    /// What it is told with a turn.
    pub(super) fn of_turn(&self) -> Option<&str> {
        self.has_moved.then_some(self.now.as_str())
    }
}

fn worktree_of(folder: &str) -> Option<&str> {
    let (_, below) = folder.rsplit_once(WORKTREES)?;
    below.split('/').next().filter(|name| !name.is_empty())
}

impl CodexConversation {
    fn works_in(&mut self, folder: &str) {
        if self.folder.now != folder {
            folder.clone_into(&mut self.folder.now);
            self.desktop.revision += 1;
        }
    }

    /// The relay has the worktree open that the conversation is to begin in, as `line` says.
    pub(super) fn opened_worktree(&mut self, line: &Value) {
        let owned = |field| text(line, field).map(str::to_owned);
        let Some((path, name)) = text(line, "path").zip(owned("name")) else {
            return;
        };
        path.clone_into(&mut self.folder.home);
        self.folder.is_chosen = true;
        self.works_in(path);
        if std::mem::replace(&mut self.has_announced_worktree, true) {
            return;
        }
        let is_created = text(line, "change") == Some("created");
        let base = match text(line, "base") {
            Some("fresh") => Some(DesktopWorktreeBase::Fresh),
            Some("head") => Some(DesktopWorktreeBase::Head),
            _ => None,
        };
        let body = ItemBody::Worktree {
            change: if is_created {
                WorktreeChange::Created
            } else {
                WorktreeChange::Opened
            },
            name,
            branch: owned("branch"),
            base,
            default_branch: owned("defaultBranch"),
        };
        self.add_worktree_row("worktree-start".to_owned(), body, true);
    }

    /// The server opened the conversation, and `answer` names its folder. Where that is gone, no
    /// command would run: the conversation goes on at home from its next turn on.
    pub(super) fn opened_in_folder(&mut self, answer: &Value) {
        let is_gone = std::mem::take(&mut self.folder.is_gone);
        let Some(folder) = text(answer, "cwd") else {
            return;
        };
        if !is_gone {
            self.works_in(folder);
            return;
        }
        // One that begins in another worktree has said so already.
        if !std::mem::replace(&mut self.folder.has_moved, true) && !self.folder.is_chosen {
            self.folder.left = worktree_of(folder).map(str::to_owned);
        }
        let home = self.folder.home.clone();
        self.works_in(&home);
    }

    /// Says after the history that the conversation is no longer in the worktree it was in.
    pub(super) fn tell_left_worktree(&mut self) {
        if let Some(name) = self.folder.left.take() {
            let id = self.next_item_id("worktree");
            let body = ItemBody::Worktree {
                change: WorktreeChange::Left,
                name,
                branch: None,
                base: None,
                default_branch: None,
            };
            self.add_worktree_row(id, body, false);
        }
    }

    fn add_worktree_row(&mut self, id: String, body: ItemBody, is_first: bool) {
        let item = ChatItem {
            id,
            order: 0,
            at: self.now,
            fallback: None,
            body,
        };
        self.add_entry(Entry::new(item), is_first);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_worktree_is_known_by_where_it_is() {
        assert_eq!(worktree_of("/w/app/.claude/worktrees/fix"), Some("fix"));
        assert_eq!(worktree_of("/w/app/.claude/worktrees/fix/src"), Some("fix"));
        assert_eq!(worktree_of("/w/app/.claude/worktrees/"), None);
        assert_eq!(worktree_of("/w/app"), None);
    }
}
