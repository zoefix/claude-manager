//! `chat.list` (stage2.md, 列表與歷史): every live conversation as its runner says it stands,
//! never paged, and a page of the recent ones from their records. `chat.listChanged` sends a
//! live conversation's entry at once when it comes to need the person or is unseen no more, and
//! otherwise at most once a second for each conversation, the latest one.
//!
//! A session is listed once, under one account (`owners.rs`): a live one only as live, under
//! the account whose runner runs it; a recent one under the account that runs it, ran it last,
//! or started it. Listed for one account, a conversation another account runs is left out.

use std::collections::HashSet;
use std::time::Duration;

use cm_proto::ApiError;
use cm_proto::chat::limits::{LIST_PAGE, MAX_LIST_PREVIOUS};
use cm_proto::chat::{
    ChatListEntry, ChatListPage, ChatListQuery, ChatRef, ConversationState, ViewerRequest,
};
use tokio::time::Instant;

use super::handlers::check;
use super::runners::RunnerStatus;
use super::service::{ChatService, Live};

/// A conversation's entry is told at most this often, unless it comes to need the person or is
/// unseen no more.
pub(crate) const LIST_EVERY: Duration = Duration::from_secs(1);
/// Pages of records one page of the list reads at most, to fill it when some of what one read
/// was left out.
const MAX_ROUNDS: usize = 4;

impl ChatService {
    pub(crate) async fn list(&self, query: ChatListQuery) -> Result<ChatListPage, ApiError> {
        self.list_kept(query, |_| true).await
    }

    /// `chat.list` with only the recent conversations `keep` takes.
    pub(crate) async fn list_kept(
        &self,
        query: ChatListQuery,
        keep: impl Fn(&ChatListEntry) -> bool + Send + Sync,
    ) -> Result<ChatListPage, ApiError> {
        check(query.validate())?;
        let wanted = query.instance;
        let hidden = self.hidden.all();
        let mut live = self.live_entries(wanted);
        live.retain(|entry| !hidden.contains(&entry.chat.session));
        let mut listed: HashSet<String> = live
            .iter()
            .map(|entry| entry.chat.session.clone())
            .collect();
        let limit = query.limit.unwrap_or(LIST_PAGE) as usize;
        let mut recent = Vec::new();
        let mut cursor = query.cursor;
        for _ in 0..MAX_ROUNDS {
            let asked = u32::try_from(limit.saturating_sub(recent.len())).unwrap_or(LIST_PAGE);
            let page = self
                .surroundings
                .archive
                .recent(wanted, cursor.as_deref(), Some(asked))
                .await?;
            for mut entry in page.recent {
                if !listed.insert(entry.chat.session.clone()) {
                    continue;
                }
                let known = self.known(&entry.chat.session).await;
                if let Some(owner) = page
                    .shared
                    .get(&entry.chat.session)
                    .and_then(|sharing| sharing.owner(known))
                {
                    entry.chat.instance = owner;
                }
                let is_elsewhere = wanted.is_some_and(|instance| {
                    known.running.is_some_and(|running| running != instance)
                });
                let is_hidden = hidden.contains(&entry.chat.session)
                    || self.hidden.is_left(
                        &entry.chat.session,
                        &entry.project,
                        entry.worktree.as_deref(),
                        entry.updated_at,
                    );
                if !is_elsewhere && !is_hidden && keep(&entry) {
                    recent.push(entry);
                }
            }
            cursor = page.cursor;
            if recent.len() >= limit || cursor.is_none() {
                break;
            }
        }
        Ok(ChatListPage {
            live,
            recent,
            cursor,
        })
    }

    /// The account's live conversations, one entry each, none of 協作's.
    pub(crate) fn live_list(&self, instance: cm_proto::chat::InstanceId) -> Vec<ChatListEntry> {
        let hidden = self.hidden.all();
        let mut live = self.live_entries(Some(instance));
        live.retain(|entry| !hidden.contains(&entry.chat.session));
        live
    }

    /// The live conversations of every account, one entry each, none of 協作's.
    pub(crate) fn live_everywhere(&self) -> Vec<ChatListEntry> {
        let hidden = self.hidden.all();
        let mut live = self.live_entries(None);
        live.retain(|entry| !hidden.contains(&entry.chat.session));
        live
    }

    /// The live conversations, one entry each.
    fn live_entries(&self, wanted: Option<cm_proto::chat::InstanceId>) -> Vec<ChatListEntry> {
        let mut entries: Vec<ChatListEntry> = self
            .lives()
            .iter()
            .filter(|live| !live.is_teams())
            .filter_map(|live| {
                let status = live.runner.status().borrow().clone();
                (!live.is_stand_in(&status.chat)).then(|| entry(live, &status))
            })
            .filter(|entry| wanted.is_none_or(|instance| entry.chat.instance == instance))
            .collect();
        // Should two runners ever hold one session, the one still going is it.
        entries.sort_by_key(|entry| {
            matches!(
                entry.state,
                ConversationState::Finished | ConversationState::Failed
            )
        });
        let mut seen = HashSet::new();
        entries.retain(|entry| seen.insert(entry.chat.session.clone()));
        entries
    }
}

/// A live conversation's entry. One with no title yet goes by its folder's name, as its runner
/// names it once its plugin says `hello`.
pub(crate) fn entry(live: &Live, status: &RunnerStatus) -> ChatListEntry {
    let title = if status.title.trim().is_empty() {
        super::runner::folder_name(&live.host.cwd)
    } else {
        status.title.clone()
    };
    let told = live.told_stand_in().filter(|told| **told != status.chat);
    let before: Vec<ChatRef> = told.into_iter().chain(&status.chain).cloned().collect();
    ChatListEntry {
        chat: status.chat.clone(),
        provider: cm_proto::provider::wire(live.host.provider),
        title,
        project: live.host.cwd.clone(),
        worktree: status.worktree.clone(),
        updated_at: status.updated_at,
        state: status.status.state,
        need: status.status.need.clone(),
        is_unseen: status.is_unseen,
        is_linux_only: false,
        parent: status.parent.clone(),
        is_headless: false,
        previous: previous(&before),
    }
}

/// The sessions `/clear` went on from and the ids it had before, of which a phone may still go by
/// one, the newest within the contract's limit.
fn previous(chain: &[ChatRef]) -> Vec<String> {
    let skip = chain.len().saturating_sub(MAX_LIST_PREVIOUS);
    chain[skip..]
        .iter()
        .map(|chat| chat.session.clone())
        .collect()
}

/// When one conversation's entry is told.
#[derive(Debug, Default)]
pub(crate) struct Throttle {
    told: Option<ChatListEntry>,
    told_at: Option<Instant>,
    waiting: Option<ChatListEntry>,
}

impl Throttle {
    /// The entry changed: what to tell now, if anything.
    pub(crate) fn offer(&mut self, entry: ChatListEntry, now: Instant) -> Option<ChatListEntry> {
        if self.told.as_ref() == Some(&entry) {
            self.waiting = None;
            return None;
        }
        let comes_to_need = entry.need.is_some()
            && self
                .told
                .as_ref()
                .is_none_or(|told| told.need != entry.need);
        // The person's look, or a turn's start: left out, a turn over within the second would
        // read as the end before it (`remote::push::policy`).
        let comes_seen = !entry.is_unseen && self.told.as_ref().is_some_and(|told| told.is_unseen);
        let is_due = self
            .told_at
            .is_none_or(|at| now.saturating_duration_since(at) >= LIST_EVERY);
        if comes_to_need || comes_seen || is_due {
            return Some(self.tell(entry, now));
        }
        self.waiting = Some(entry);
        None
    }

    /// When the entry waiting is to be told.
    pub(crate) fn due(&self) -> Option<Instant> {
        self.waiting.as_ref()?;
        Some(self.told_at.map_or_else(Instant::now, |at| at + LIST_EVERY))
    }

    pub(crate) fn take_due(&mut self, now: Instant) -> Option<ChatListEntry> {
        let entry = self.waiting.take()?;
        Some(self.tell(entry, now))
    }

    fn tell(&mut self, entry: ChatListEntry, now: Instant) -> ChatListEntry {
        self.waiting = None;
        self.told = Some(entry.clone());
        self.told_at = Some(now);
        entry
    }
}

#[cfg(test)]
mod tests {
    use cm_proto::chat::{ChatNeed, ChatRef, ConversationState, Timestamp};

    use super::*;

    fn entry(state: ConversationState, need: Option<ChatNeed>) -> ChatListEntry {
        ChatListEntry {
            chat: ChatRef {
                instance: "0194e3a0-0000-7000-8000-000000000001".parse().unwrap(),
                session: "33333333-2222-4333-8444-555555555555".into(),
            },
            provider: cm_proto::chat::Provider::Claude,
            title: "t".into(),
            project: "/p".into(),
            worktree: None,
            updated_at: Timestamp::UNIX_EPOCH,
            state,
            need,
            is_unseen: false,
            is_linux_only: false,
            parent: None,
            is_headless: false,
            previous: Vec::new(),
        }
    }

    #[test]
    fn tells_a_need_at_once_and_the_rest_once_a_second() {
        let start = Instant::now();
        let mut throttle = Throttle::default();
        let replying = entry(ConversationState::Replying, None);
        assert!(throttle.offer(replying.clone(), start).is_some());
        assert!(throttle.offer(replying, start).is_none(), "unchanged");
        let idle = entry(ConversationState::Idle, None);
        assert!(throttle.offer(idle.clone(), start).is_none());
        assert_eq!(throttle.due(), Some(start + LIST_EVERY));
        let asking = entry(
            ConversationState::NeedsApproval,
            Some(ChatNeed::Approval {
                tool: "Bash".into(),
                subject: "ls".into(),
            }),
        );
        assert!(
            throttle.offer(asking, start).is_some(),
            "a need goes at once"
        );
        assert!(
            throttle.due().is_none(),
            "and takes the place of what waited"
        );
        assert!(throttle.offer(idle.clone(), start).is_none());
        assert_eq!(throttle.take_due(start + LIST_EVERY), Some(idle));
    }

    #[test]
    fn a_quick_turn_after_an_unseen_end_is_told_from_its_start() {
        let start = Instant::now();
        let mut throttle = Throttle::default();
        let replying = entry(ConversationState::Replying, None);
        let ended = ChatListEntry {
            is_unseen: true,
            ..entry(ConversationState::Idle, None)
        };
        assert!(throttle.offer(ended.clone(), start).is_some());
        assert_eq!(throttle.offer(replying.clone(), start), Some(replying));
        assert!(
            throttle.offer(ended.clone(), start).is_none(),
            "coming unseen waits its second"
        );
        assert_eq!(throttle.take_due(start + LIST_EVERY), Some(ended));
    }

    #[test]
    fn names_the_newest_sessions_cleared_before() {
        let chat = |n: usize| ChatRef {
            instance: "0194e3a0-0000-7000-8000-000000000001".parse().unwrap(),
            session: format!("{n:08}-2222-4333-8444-555555555555"),
        };
        assert!(previous(&[]).is_empty());
        let chain: Vec<ChatRef> = (0..MAX_LIST_PREVIOUS + 3).map(chat).collect();
        let named = previous(&chain);
        assert_eq!(named.len(), MAX_LIST_PREVIOUS);
        assert_eq!(named.first(), Some(&chat(3).session), "oldest kept first");
        assert_eq!(named.last(), Some(&chat(MAX_LIST_PREVIOUS + 2).session));
    }
}
