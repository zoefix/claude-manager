use pretty_assertions::assert_eq;

use super::super::envelope::push_collapse_id;
use super::super::frame::PADDING_BLOCK;
use super::*;
use crate::codec::IGNORABLE;
use crate::push::{PushKind, PushNotification};

const COMPUTER_ID: ComputerId = ComputerId::from_bytes([1; 16]);

fn finished(provider: Provider) -> PushMessage {
    PushMessage {
        kind: PushMessageKind::Finished,
        computer: COMPUTER_ID,
        account: [2; 16],
        conversation: Some([3; 16]),
        provider,
        card: None,
        title: PushText {
            text: "修正登入頁".to_owned(),
            is_cut: false,
        },
        detail: None,
        words: Vec::new(),
        quota: None,
        crew: None,
        actions: PushActions::NONE,
        fallback: "Codex 做完了".to_owned(),
        collapse_id: push_collapse_id(&COMPUTER_ID, "Qm9vazEyMzQ1Njc4OTAx").unwrap(),
        created_at_millis: 1,
    }
}

/// The fields inside the padding.
fn fields(encoded: &[u8]) -> &[u8] {
    let len = usize::from(u16::from_be_bytes([encoded[1], encoded[2]]));
    &encoded[PREFIX_LEN..PREFIX_LEN + len]
}

#[test]
fn claude_is_never_written_and_codex_is_one_field_more() {
    let claude = finished(Provider::Claude).encode().unwrap();
    let codex = finished(Provider::Codex).encode().unwrap();
    let (before, after) = (fields(&claude), fields(&codex));
    let mut one_more = before.to_vec();
    one_more.extend([IGNORABLE | 0x30, 0, 1, 1]);
    assert_eq!(after, one_more);
    assert_eq!(codex.len(), PADDING_BLOCK, "nor is the message any longer");
    for provider in [Provider::Claude, Provider::Codex] {
        let message = finished(provider);
        assert_eq!(
            PushMessage::decode(&message.encode().unwrap()).unwrap(),
            message
        );
    }
}

#[test]
fn an_older_phone_shows_one_of_codex_as_any_other() {
    let encoded = finished(Provider::Codex).encode().unwrap();
    let older = PushNotification::decode(&encoded).unwrap();
    assert_eq!(older.kind, PushKind::Finished);
    assert_eq!(older.title, "修正登入頁");
    assert_eq!(older.body, "Codex 做完了");
}

#[test]
fn a_provider_it_does_not_know_leaves_the_rest_readable() {
    let encoded = finished(Provider::Codex).encode().unwrap();
    let mut newer = fields(&encoded).to_vec();
    *newer.last_mut().unwrap() = 9;
    let read = PushMessage::decode(&frame::pad(&newer).unwrap()).unwrap();
    assert_eq!(read, finished(Provider::Unknown));
    assert!(read.encode().is_err(), "no computer writes one");
}
