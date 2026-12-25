use cm_chat_proto::{ChatControls, ChatItem, ChatSnapshot, ConversationState, ItemBody};

use super::*;

fn chat() -> ChatRef {
    ChatRef {
        instance: uuid::Uuid::from_bytes([1; 16]).into(),
        session: "33333333-2222-4333-8444-555555555555".into(),
    }
}

fn at(second: i64) -> Timestamp {
    Timestamp::from_second(1_800_000_000 + second).unwrap()
}

fn status(is_live: bool, cannot_send: Option<CannotSend>) -> ChatStatus {
    ChatStatus {
        state: ConversationState::Finished,
        need: None,
        is_live,
        turn_started_at: None,
        turn_tokens: 0,
        cannot_send,
        cannot_resume: None,
        is_unseen: false,
        engine_block: None,
        cannot_start: None,
        codex_block: None,
    }
}

fn snapshot(status: ChatStatus, next: u64) -> ChatOpened {
    ChatOpened::Snapshot(Box::new(ChatSnapshot {
        chat: chat(),
        provider: cm_chat_proto::Provider::Claude,
        epoch: "record".into(),
        next,
        title: "Fix login".into(),
        cwd: "/p".into(),
        status,
        controls: ChatControls::default(),
        queue: Vec::new(),
        items: vec![ChatItem {
            id: "i1".into(),
            order: 1,
            at: at(5),
            fallback: None,
            body: ItemBody::User {
                text: "hi".into(),
                text_total: None,
                images: Vec::new(),
                from_queue: false,
                is_automatic: false,
                is_report: false,
                reference: None,
            },
        }],
        earlier: None,
        kept: None,
    }))
}

#[test]
fn a_conversation_nothing_runs_is_said_again_once_each_time_it_changes() {
    let mut standing = Standing::default();
    standing.opened(
        &chat(),
        None,
        &snapshot(status(false, Some(CannotSend::NotRunning)), 1),
    );
    assert_eq!(standing.waiting(), Some(&chat()));
    assert!(standing.again(&chat(), None).is_none(), "as it was told");
    let off = standing
        .again(&chat(), Some(CannotResume::FolderGone))
        .expect("the folder went");
    assert_eq!(off.epoch, "record");
    assert_eq!(off.next, 1, "no new number");
    assert_eq!(off.events.len(), 1);
    assert_eq!(off.events[0].seq, 0);
    assert_eq!(off.events[0].at, at(5), "when it last moved");
    let ChatEventBody::StatusChanged { status: said } = &off.events[0].body else {
        panic!("{off:?}");
    };
    assert_eq!(said.cannot_resume, Some(CannotResume::FolderGone));
    assert_eq!(said.cannot_send, Some(CannotSend::NotRunning));
    assert!(
        standing
            .again(&chat(), Some(CannotResume::FolderGone))
            .is_none()
    );
    let on = standing.again(&chat(), None).expect("back again");
    let ChatEventBody::StatusChanged { status: said } = &on.events[0].body else {
        panic!("{on:?}");
    };
    assert_eq!(said.cannot_resume, None);
}

#[test]
fn only_a_conversation_nothing_runs_is_looked_at_again() {
    let mut standing = Standing::default();
    assert_eq!(standing.waiting(), None, "nothing opened");
    standing.opened(&chat(), None, &snapshot(status(true, None), 4));
    assert_eq!(standing.waiting(), None, "live");
    assert!(
        standing
            .again(&chat(), Some(CannotResume::NoRecord))
            .is_none()
    );
    standing.opened(
        &chat(),
        None,
        &snapshot(status(false, Some(CannotSend::InUse)), 1),
    );
    assert_eq!(standing.waiting(), None, "a tab of the app has it");

    // It ends while the phone watches: the status the phone heard is the one said again.
    standing.opened(&chat(), None, &snapshot(status(true, None), 4));
    let ended = ChatEventBatch {
        chat: chat(),
        epoch: "e1".into(),
        events: vec![ChatEvent {
            seq: 4,
            at: at(9),
            body: ChatEventBody::StatusChanged {
                status: status(false, Some(CannotSend::NotRunning)),
            },
        }],
        next: 5,
    };
    standing.heard(&chat(), &ended);
    let again = standing
        .again(&chat(), Some(CannotResume::FolderGone))
        .unwrap();
    assert_eq!((again.epoch.as_str(), again.next), ("e1", 5));
    assert_eq!((again.events[0].seq, again.events[0].at), (4, at(9)));

    standing.forget();
    assert_eq!(standing.waiting(), None, "it went on as another");
}

#[test]
fn events_opened_after_a_gap_keep_the_epoch_asked_for() {
    let mut standing = Standing::default();
    let opened = ChatOpened::Events {
        events: vec![ChatEvent {
            seq: 7,
            at: at(1),
            body: ChatEventBody::StatusChanged {
                status: status(false, Some(CannotSend::NotRunning)),
            },
        }],
        next: 8,
        has_later: false,
    };
    standing.opened(&chat(), Some("e2"), &opened);
    let again = standing
        .again(&chat(), Some(CannotResume::NoRecord))
        .unwrap();
    assert_eq!((again.epoch.as_str(), again.next), ("e2", 8));
}

#[test]
fn folders_accounts_and_nothing_else_may_change_whether_it_goes_on() {
    use cm_model::FolderId;
    use cm_proto::Removed;
    assert!(is_about_going_on(&Event::FolderRemoved(Removed {
        id: FolderId::generate()
    })));
    assert!(!is_about_going_on(&Event::ProxyRemoved(Removed {
        id: cm_model::ProxyId::generate()
    })));
}
