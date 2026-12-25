//! The last conversation in each of a repository's worktrees, which their list offers to go on
//! with. The bridge finds Claude's by its records there; those with Codex are in the account's own
//! list, which the daemon has read already (`crate::codex`).

use cm_chat::wire::{BridgeMessage, WorktreeMessage, WorktreeRow};
use cm_proto::chat::Provider;
use cm_proto::provider::known;
use cm_store::CodexThreadRecord;

use crate::chat::Live;
use crate::chat::service::ChatService;

impl ChatService {
    /// `line` of `live`'s bridge: in a list of worktrees each names its last conversation, whoever
    /// that is with. Where the account's list cannot be read, it stays as the bridge told it. Those
    /// an agent keeps for itself are for the accounts that have it.
    pub(in crate::chat) async fn with_codex_in_worktrees(
        &self,
        live: &Live,
        mut line: BridgeMessage,
    ) -> BridgeMessage {
        if let BridgeMessage::Worktree(WorktreeMessage::WorktreeList { worktrees, .. }) = &mut line
        {
            let instance = live.host.instance;
            let archive = &self.surroundings.archive;
            if worktrees.iter().any(|row| row.keeper.is_some()) {
                let account = archive.providers(instance).await;
                let has = |keeper| known(keeper).is_some_and(|keeper| account.contains(&keeper));
                worktrees.retain(|row| row.keeper.is_none_or(has));
            }
            match archive.codex_threads(instance).await {
                Ok(threads) => name_last(worktrees, &threads),
                Err(error) => {
                    tracing::warn!(%instance, code = %error.code, "could not tell which conversations with Codex are in worktrees");
                }
            }
        }
        line
    }
}

/// Has each of `rows` name the one of `threads`, the last spoken in first, that ran there last,
/// unless one with Claude was spoken in since.
fn name_last(rows: &mut [WorktreeRow], threads: &[CodexThreadRecord]) {
    for row in rows {
        let ran_there = |thread: &&CodexThreadRecord| !thread.is_archived && thread.cwd == row.path;
        let Some(thread) = threads.iter().find(ran_there) else {
            continue;
        };
        let spoken_in_at = u64::try_from(thread.updated_at.as_millisecond()).ok();
        // Without a conversation the time is that of the worktree itself.
        if row.session.is_none() || spoken_in_at > row.last_active_at {
            row.session = Some(thread.thread.clone());
            row.last_active_at = spoken_in_at;
            row.provider = Provider::Codex;
        }
    }
}

#[cfg(test)]
mod tests {
    use jiff::Timestamp;
    use pretty_assertions::assert_eq;

    use super::*;

    const PATH: &str = "/work/app/.claude/worktrees/fix-login";

    fn row(claudes: Option<&str>, last_active_at: u64) -> WorktreeRow {
        WorktreeRow {
            path: PATH.to_owned(),
            name: "fix-login".to_owned(),
            branch: Some("worktree-fix-login".to_owned()),
            changes: None,
            ahead: None,
            last_active_at: Some(last_active_at),
            session: claudes.map(str::to_owned),
            provider: Provider::Claude,
            keeper: None,
            is_busy: false,
            is_locked: false,
        }
    }

    fn thread(name: &str, cwd: &str, spoken_in_at: i64) -> CodexThreadRecord {
        let at = Timestamp::from_millisecond(spoken_in_at).unwrap();
        CodexThreadRecord {
            thread: name.to_owned(),
            cwd: cwd.to_owned(),
            title: None,
            preview: None,
            is_headless: false,
            is_archived: false,
            created_at: at,
            updated_at: at,
        }
    }

    /// A row's conversation, its time and whom it is with.
    type Named = (Option<String>, Option<u64>, Provider);

    /// What `row` names once `threads` are known.
    fn named(mut row: WorktreeRow, threads: &[CodexThreadRecord]) -> Named {
        name_last(std::slice::from_mut(&mut row), threads);
        (row.session, row.last_active_at, row.provider)
    }

    fn with(name: &str, spoken_in_at: u64, provider: Provider) -> Named {
        (Some(name.to_owned()), Some(spoken_in_at), provider)
    }

    #[test]
    fn one_with_codex_is_named_where_claude_has_none_even_if_the_worktree_changed_since() {
        let threads = [thread("newer", PATH, 2_000), thread("older", PATH, 1_000)];
        let named = named(row(None, 5_000), &threads);
        assert_eq!(named, with("newer", 2_000, Provider::Codex));
    }

    #[test]
    fn of_one_with_each_the_last_spoken_in_is_named() {
        let threads = [thread("codexs", PATH, 2_000)];
        let before = named(row(Some("claudes"), 1_999), &threads);
        assert_eq!(before, with("codexs", 2_000, Provider::Codex));
        let after = named(row(Some("claudes"), 2_000), &threads);
        assert_eq!(after, with("claudes", 2_000, Provider::Claude));
    }

    #[test]
    fn one_that_ran_elsewhere_or_is_put_away_is_not_named() {
        let archived = CodexThreadRecord {
            is_archived: true,
            ..thread("archived", PATH, 4_000)
        };
        let threads = [
            archived,
            thread("the project's", "/work/app", 3_000),
            thread("another's", &format!("{PATH}-2"), 2_000),
            thread("below", &format!("{PATH}/web"), 1_000),
        ];
        let named = named(row(None, 5_000), &threads);
        assert_eq!(named, (None, Some(5_000), Provider::Claude));
    }
}
