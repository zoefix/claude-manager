//! Which accounts' lists, and which accounts' titles a phone sees outside its list, may have
//! changed, from the daemon's events and the index's own notices to each.

use std::sync::{Arc, Weak};

use cm_chat_proto::InstanceId;
use cm_proto::Event;
use tokio::sync::broadcast;
use tokio::sync::broadcast::error::RecvError;

use crate::daemon::Daemon;

/// The accounts a change touches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Touched {
    Nothing,
    One(InstanceId),
    All,
}

fn chat_id(account: cm_model::InstanceId) -> InstanceId {
    InstanceId::from(account.as_uuid())
}

/// What `event` touches: of the lists, and of the titles. A title is made only of which
/// conversations there are and how they read, the person's names, and the accounts' own folders.
fn touched(event: &Event) -> (Touched, Touched) {
    let both = |account| (Touched::One(account), Touched::One(account));
    match event {
        Event::ConversationIndexChanged(changed) => both(chat_id(changed.instance)),
        Event::ConversationLabelsChanged(labels) => both(chat_id(labels.instance)),
        Event::ChatListChanged(changed) => {
            (Touched::One(changed.entry.chat.instance), Touched::Nothing)
        }
        Event::ChatTasks(tasks) => (Touched::One(tasks.chat.instance), Touched::Nothing),
        Event::ChatHostChanged(host) => (Touched::One(chat_id(host.instance)), Touched::Nothing),
        Event::InstanceStatus(status) => (
            Touched::One(InstanceId::from(status.instance.as_uuid())),
            Touched::Nothing,
        ),
        // Which host went says no account: every list is read.
        Event::ChatHostRemoved(_) => (Touched::All, Touched::Nothing),
        // Nor whose own a folder is.
        Event::FolderChanged(_) | Event::FolderRemoved(_) => (Touched::All, Touched::All),
        _ => (Touched::Nothing, Touched::Nothing),
    }
}

fn tell(to: &broadcast::Sender<InstanceId>, touched: Touched, daemon: &Weak<Daemon>) {
    match touched {
        Touched::Nothing => {}
        Touched::One(account) => {
            let _ = to.send(account);
        }
        Touched::All => {
            if let Some(daemon) = daemon.upgrade() {
                for (id, _) in daemon.instances.all_with_ids() {
                    let _ = to.send(chat_id(id));
                }
            }
        }
    }
}

/// Tells `lists` and `titles` of the accounts whose lists, or titles, may have changed, until the
/// daemon stops.
pub(super) fn follow(
    daemon: &Arc<Daemon>,
    lists: broadcast::Sender<InstanceId>,
    titles: broadcast::Sender<InstanceId>,
) {
    let mut events = daemon.events.subscribe();
    // What changed in an index since each last read it, whoever read it since.
    let mut lists_told = daemon.conversation_index.lists_told();
    let mut titles_told = daemon.conversation_index.titles_told();
    let shutdown = daemon.shutdown.clone();
    let weak = Arc::downgrade(daemon);
    tokio::spawn(async move {
        loop {
            let (for_lists, for_titles) = tokio::select! {
                () = shutdown.cancelled() => return,
                event = events.recv() => match event {
                    Ok(event) => touched(&event),
                    Err(RecvError::Lagged(_)) => (Touched::All, Touched::All),
                    Err(RecvError::Closed) => return,
                },
                told = lists_told.recv() => match told {
                    Ok(id) => (Touched::One(chat_id(id)), Touched::Nothing),
                    Err(RecvError::Lagged(_)) => (Touched::All, Touched::Nothing),
                    Err(RecvError::Closed) => return,
                },
                told = titles_told.recv() => match told {
                    Ok(id) => (Touched::Nothing, Touched::One(chat_id(id))),
                    Err(RecvError::Lagged(_)) => (Touched::Nothing, Touched::All),
                    Err(RecvError::Closed) => return,
                },
            };
            tell(&lists, for_lists, &weak);
            tell(&titles, for_titles, &weak);
        }
    });
}

#[cfg(test)]
mod tests {
    use cm_chat_proto::{ChatListChanged, ChatListEntry, ChatRef, ConversationState, Timestamp};
    use cm_proto::{ConversationIndexChanged, ConversationLabels};

    use super::*;

    fn account() -> cm_model::InstanceId {
        cm_model::InstanceId::from(uuid::Uuid::from_bytes([0xa1; 16]))
    }

    #[test]
    fn a_title_hears_of_what_it_is_made_of_alone() {
        let one = Touched::One(chat_id(account()));
        let changed = Event::ConversationIndexChanged(ConversationIndexChanged {
            instance: account(),
        });
        assert_eq!(touched(&changed), (one, one));
        let labels = Event::ConversationLabelsChanged(ConversationLabels {
            instance: account(),
            labels: Vec::new(),
        });
        assert_eq!(touched(&labels), (one, one));
        let entry = ChatListEntry {
            chat: ChatRef {
                instance: chat_id(account()),
                session: "s".to_owned(),
            },
            provider: cm_chat_proto::Provider::Claude,
            title: String::new(),
            project: String::new(),
            worktree: None,
            updated_at: Timestamp::UNIX_EPOCH,
            state: ConversationState::Replying,
            need: None,
            is_unseen: false,
            is_linux_only: false,
            parent: None,
            is_headless: false,
            previous: Vec::new(),
        };
        let listed = Event::ChatListChanged(Box::new(ChatListChanged { entry }));
        assert_eq!(
            touched(&listed),
            (one, Touched::Nothing),
            "what a conversation is doing is no title"
        );
    }
}
