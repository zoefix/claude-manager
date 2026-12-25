use pretty_assertions::assert_eq;
use proptest::prelude::*;

use super::*;
use crate::codec::IGNORABLE;
use crate::push::envelope::push_collapse_id;
use crate::push::fields::{ACTION_ALLOW, ACTION_DENY};
use crate::push::frame::PADDING_BLOCK;
use crate::push::limits::{MAX_COLLAPSE_TAG_LEN, SERVER_PAYLOAD_LIMIT};
use crate::push::notification::{MAX_PUSH_TEXT_LEN, PUSH_SERVICE_LIMIT};
use crate::push::{PushKeyRing, PushKind, PushNotification};

const COMPUTER_ID: ComputerId = ComputerId::from_bytes([1; 16]);

fn said(text: &str) -> PushText {
    PushText {
        text: text.to_owned(),
        is_cut: false,
    }
}

fn message(kind: PushMessageKind, detail: Option<PushMessageDetail>) -> PushMessage {
    PushMessage {
        kind,
        computer: COMPUTER_ID,
        account: [2; 16],
        conversation: Some([3; 16]),
        provider: Provider::Claude,
        card: kind.has_card().then(|| "request-7".to_owned()),
        title: said("修正登入頁"),
        detail,
        words: Vec::new(),
        quota: None,
        crew: None,
        actions: PushActions::NONE,
        fallback: "需要你 · 修正登入頁".to_owned(),
        collapse_id: push_collapse_id(&COMPUTER_ID, "Qm9vazEyMzQ1Njc4OTAx").unwrap(),
        created_at_millis: 1_795_000_000_000,
    }
}

fn approval() -> PushMessage {
    let mut approval = message(
        PushMessageKind::Approval,
        Some(PushMessageDetail::Command {
            tool: said("Bash"),
            command: said("pnpm test -- auth"),
            explanation: said("Run the auth tests"),
        }),
    );
    approval.actions = PushActions {
        allow: true,
        deny: true,
    };
    approval
}

fn every_kind() -> Vec<PushMessage> {
    let mut withdraw = message(PushMessageKind::Withdraw, None);
    withdraw.conversation = None;
    withdraw.title = PushText::default();
    withdraw.fallback.clear();
    vec![
        approval(),
        message(
            PushMessageKind::Question,
            Some(PushMessageDetail::Question {
                count: 2,
                first: said("要用哪個資料庫？"),
            }),
        ),
        message(PushMessageKind::PlanReview, None),
        message(PushMessageKind::NeedsYou, None),
        message(
            PushMessageKind::Finished,
            Some(PushMessageDetail::Line {
                text: PushText {
                    text: "登入頁修好了".to_owned(),
                    is_cut: true,
                },
            }),
        ),
        message(
            PushMessageKind::Failed,
            Some(PushMessageDetail::Error {
                reason: said("claude exited"),
            }),
        ),
        withdraw,
        message(PushMessageKind::Other(42), None),
    ]
}

/// Every field at its limit, in characters of three bytes where text allows it.
fn largest() -> PushMessage {
    let wide = |limit: usize| PushText {
        text: "界".repeat(limit / 3) + &"a".repeat(limit % 3),
        is_cut: true,
    };
    let mut largest = approval();
    largest.computer = ComputerId::from_bytes([0xff; 16]);
    largest.account = [0xff; 16];
    largest.conversation = Some([0xff; 16]);
    largest.card = Some("c".repeat(MAX_CARD_ID_LEN));
    largest.title = wide(MAX_CONVERSATION_TITLE_LEN);
    largest.fallback = wide(MAX_FALLBACK_LEN).text;
    largest.collapse_id =
        push_collapse_id(&largest.computer, &"t".repeat(MAX_COLLAPSE_TAG_LEN)).unwrap();
    largest.created_at_millis = u64::MAX;
    largest.provider = Provider::Codex;
    largest.detail = Some(PushMessageDetail::Command {
        tool: wide(MAX_TOOL_LEN),
        command: wide(MAX_COMMAND_LEN),
        explanation: wide(MAX_EXPLANATION_LEN),
    });
    largest.actions = PushActions {
        allow: false,
        deny: true,
    };
    largest
}

/// What `frame::pad` makes of `fields`, written in the order given.
fn framed(fields: &[(u8, &[u8])]) -> Zeroizing<Vec<u8>> {
    let mut writer = Writer::with_capacity(2048);
    for (number, value) in fields {
        writer.field(*number, value).unwrap();
    }
    frame::pad(&writer.into_bytes()).unwrap()
}

fn field(number: u8, value: &[u8]) -> (u8, &[u8]) {
    (number, value)
}

static ONES: [u8; 16] = [1; 16];
static TWOS: [u8; 16] = [2; 16];
static THREES: [u8; 16] = [3; 16];
static CREATED: [u8; 8] = [0; 8];

/// The fields every reader needs, for a kind and what follows them.
fn fields_of<'a>(kind: &'a [u8], extra: &[(u8, &'a [u8])]) -> Vec<(u8, &'a [u8])> {
    let mut fields = vec![
        field(KIND, kind),
        field(COMPUTER, &ONES),
        field(ACCOUNT, &TWOS),
        field(CONVERSATION, &THREES),
        field(TITLE, "修正登入頁".as_bytes()),
        field(BODY, "等你核准".as_bytes()),
        field(
            COLLAPSE_ID,
            b"01010101010101010101010101010101.Qm9vazEyMzQ1Njc4OTAx",
        ),
        field(CREATED_AT, &CREATED),
    ];
    fields.extend_from_slice(extra);
    fields
}

fn apns_body(collapse_id: &str, text: &str) -> String {
    format!(
        r#"{{"aps":{{"alert":{{"body":"Agent Manager has new activity"}},"mutable-content":1}},"cm":{{"t":"alert","c":"{collapse_id}","p":"{text}"}}}}"#
    )
}

fn fcm_data(collapse_id: &str, text: &str) -> String {
    format!(r#"{{"t":"alert","c":"{collapse_id}","p":"{text}"}}"#)
}

#[test]
fn every_kind_round_trips() {
    for message in every_kind() {
        let encoded = message.encode().unwrap();
        assert_eq!(PushMessage::decode(&encoded).unwrap(), message);
    }
}

#[test]
fn a_reader_of_only_the_first_fields_still_shows_every_kind() {
    for message in every_kind() {
        let older = PushNotification::decode(&message.encode().unwrap()).unwrap();
        let kind = match message.kind {
            PushMessageKind::Finished => PushKind::Finished,
            PushMessageKind::Failed => PushKind::Failed,
            PushMessageKind::Withdraw => PushKind::Withdraw,
            PushMessageKind::Other(code) => PushKind::Other(code),
            _ => PushKind::NeedsYou,
        };
        assert_eq!(older.kind, kind);
        assert_eq!(older.computer, message.computer);
        assert_eq!(older.account, message.account);
        assert_eq!(older.conversation, message.conversation);
        assert_eq!(older.title, message.title.text);
        assert_eq!(older.body, message.fallback);
        assert_eq!(older.collapse_id, message.collapse_id);
        assert_eq!(older.created_at_millis, message.created_at_millis);
    }
}

#[test]
fn an_older_computers_notification_reads_as_its_kind_without_detail() {
    for (kind, read) in [
        (PushKind::NeedsYou, PushMessageKind::NeedsYou),
        (PushKind::Finished, PushMessageKind::Finished),
        (PushKind::Failed, PushMessageKind::Failed),
        (PushKind::Withdraw, PushMessageKind::Withdraw),
        (PushKind::Other(99), PushMessageKind::Other(99)),
    ] {
        let older = PushNotification {
            kind,
            computer: COMPUTER_ID,
            account: [2; 16],
            conversation: Some([3; 16]),
            title: "界".repeat(85),
            body: "等你核准：cargo test".repeat(50),
            collapse_id: "conversation-3".to_owned(),
            created_at_millis: 7,
        };
        let message = PushMessage::decode(&older.encode().unwrap()).unwrap();
        assert_eq!(message.kind, read);
        assert_eq!(message.card, None);
        assert_eq!(message.detail, None);
        assert!(message.actions.is_empty());
        assert_eq!(message.title, said(&older.title));
        assert_eq!(message.fallback, older.body);
        assert_eq!(message.collapse_id, older.collapse_id);
        assert_eq!(message.created_at_millis, 7);
    }
}

#[test]
fn kinds_and_fields_from_a_newer_computer_read_as_a_plain_notification() {
    let allow_and_more = [ACTION_ALLOW | ACTION_DENY | 0xf0];
    let newer = [42];
    let unknown_need = [9];
    let card_fields = [
        field(CARD, b"request-7"),
        field(ACTIONS, &allow_and_more),
        field(COMMAND, b"rm -rf build"),
        field(IGNORABLE | 0x70, b"later"),
    ];

    let mut with_need = vec![field(NEED, &unknown_need)];
    with_need.extend_from_slice(&card_fields);
    let needs = framed(&fields_of(&[KIND_NEEDS_YOU], &with_need));
    let message = PushMessage::decode(&needs).unwrap();
    assert_eq!(message.kind, PushMessageKind::NeedsYou);
    assert_eq!(message.card, None);
    assert_eq!(message.detail, None);
    assert!(message.actions.is_empty());
    assert_eq!(message.fallback, "等你核准");
    assert_eq!(
        PushNotification::decode(&needs).unwrap().kind,
        PushKind::NeedsYou
    );

    let other = framed(&fields_of(&newer, &card_fields));
    let message = PushMessage::decode(&other).unwrap();
    assert_eq!(message.kind, PushMessageKind::Other(42));
    assert_eq!((message.card, message.detail), (None, None));
    assert!(message.actions.is_empty());
    assert_eq!(
        PushNotification::decode(&other).unwrap().kind,
        PushKind::Other(42)
    );

    // A newer field marked as one an older reader may not skip is refused by both.
    let required = framed(&fields_of(&[KIND_FINISHED], &[field(0x09, b"x")]));
    assert_eq!(
        PushMessage::decode(&required).err(),
        Some(FormatError::UnknownField(9))
    );
    assert_eq!(
        PushNotification::decode(&required).err(),
        Some(FormatError::UnknownField(9))
    );
}

#[test]
fn a_kind_that_needs_a_card_but_names_none_reads_as_needs_you() {
    let approval = [NEED_APPROVAL];
    let allow = [ACTION_ALLOW | ACTION_DENY];
    let without_card = framed(&fields_of(
        &[KIND_NEEDS_YOU],
        &[
            field(NEED, &approval),
            field(ACTIONS, &allow),
            field(COMMAND, b"ls"),
        ],
    ));
    let message = PushMessage::decode(&without_card).unwrap();
    assert_eq!(message.kind, PushMessageKind::NeedsYou);
    assert!(message.actions.is_empty());
    assert_eq!(message.detail, None);

    let mut no_conversation = fields_of(
        &[KIND_NEEDS_YOU],
        &[
            field(NEED, &approval),
            field(CARD, b"request-7"),
            field(COMMAND, b"ls"),
        ],
    );
    no_conversation.retain(|(number, _)| *number != CONVERSATION);
    let message = PushMessage::decode(&framed(&no_conversation)).unwrap();
    assert_eq!(message.kind, PushMessageKind::NeedsYou);
    assert_eq!(message.card, None);
}

#[test]
fn actions_are_cut_down_to_what_the_notification_shows() {
    let approval_need = [NEED_APPROVAL];
    let both = [ACTION_ALLOW | ACTION_DENY];
    let command_cut = CUT_COMMAND.to_be_bytes();
    let read = |extra: &[(u8, &[u8])]| {
        let mut fields = vec![field(NEED, &approval_need), field(CARD, b"request-7")];
        fields.extend_from_slice(extra);
        PushMessage::decode(&framed(&fields_of(&[KIND_NEEDS_YOU], &fields))).unwrap()
    };
    let deny_only = PushActions {
        allow: false,
        deny: true,
    };

    assert_eq!(read(&[field(ACTIONS, &both)]).actions, deny_only);
    assert_eq!(
        read(&[
            field(ACTIONS, &both),
            field(CUT, &command_cut),
            field(COMMAND, b"ls -la"),
        ])
        .actions,
        deny_only
    );
    let whole = read(&[field(ACTIONS, &both), field(COMMAND, b"ls -la")]);
    assert_eq!(whole.actions, both_actions());
    assert_eq!(whole.actions_to_offer(true), both_actions());
    assert_eq!(whole.actions_to_offer(false), deny_only);
    assert!(read(&[]).actions.is_empty());

    let finished = framed(&fields_of(&[KIND_FINISHED], &[field(ACTIONS, &both)]));
    assert!(PushMessage::decode(&finished).unwrap().actions.is_empty());
}

fn both_actions() -> PushActions {
    PushActions {
        allow: true,
        deny: true,
    }
}

#[test]
fn a_message_that_breaks_a_rule_is_not_sealed() {
    let refused = |change: fn(&mut PushMessage)| {
        let mut message = approval();
        change(&mut message);
        message.encode().err()
    };
    let value = |what| Some(FormatError::Value(what));
    assert_eq!(
        refused(|message| message.detail = None),
        value("the actions")
    );
    assert_eq!(refused(|message| message.card = None), value("the card"));
    assert_eq!(
        refused(|message| message.conversation = None),
        value("the card")
    );
    assert_eq!(
        refused(|message| {
            message.kind = PushMessageKind::Finished;
            message.actions = PushActions::NONE;
        }),
        value("the card")
    );
    assert_eq!(
        refused(|message| {
            message.detail = Some(PushMessageDetail::Line { text: said("done") });
            message.actions = PushActions::NONE;
        }),
        value("the detail")
    );
    assert_eq!(
        refused(|message| {
            message.detail = Some(PushMessageDetail::Command {
                tool: said("Bash"),
                command: PushText::default(),
                explanation: PushText::default(),
            });
            message.actions = PushActions::NONE;
        }),
        value("the command")
    );
    assert_eq!(
        refused(|message| message.kind = PushMessageKind::Other(1)),
        value("the kind")
    );
    assert_eq!(
        refused(|message| message.computer = ComputerId::from_bytes([9; 16])),
        value("the collapse id")
    );
    assert_eq!(
        refused(|message| message.collapse_id = "conversation-3".to_owned()),
        value("the collapse id")
    );
    assert!(matches!(
        refused(|message| message.title.text = "a".repeat(MAX_CONVERSATION_TITLE_LEN + 1)),
        Some(FormatError::TooLong { .. })
    ));
    assert!(matches!(
        refused(|message| message.fallback = "a".repeat(MAX_FALLBACK_LEN + 1)),
        Some(FormatError::TooLong { .. })
    ));
    assert_eq!(
        refused(|message| message.card = Some("request 7".to_owned())),
        Some(FormatError::Text("the card"))
    );

    let mut question = every_kind().remove(1);
    question.detail = Some(PushMessageDetail::Question {
        count: 0,
        first: said("?"),
    });
    assert_eq!(question.encode().err(), value("the question count"));
}

#[test]
fn text_that_could_disguise_a_notification_is_refused_on_both_sides() {
    for spoof in ["\nApproved", "\u{202E}", "\u{2066}", "\u{200B}"] {
        let mut message = approval();
        message.detail = Some(PushMessageDetail::Command {
            tool: said("Bash"),
            command: said(&format!("ls{spoof}")),
            explanation: PushText::default(),
        });
        assert_eq!(
            message.encode().err(),
            Some(FormatError::Text("the command")),
            "{spoof:?}"
        );
        let command = format!("ls{spoof}");
        let read = framed(&fields_of(
            &[KIND_FAILED],
            &[field(COMMAND, command.as_bytes())],
        ));
        // Checked even where the kind does not use it.
        assert_eq!(
            PushMessage::decode(&read).err(),
            Some(FormatError::Text("the command")),
            "{spoof:?}"
        );
    }
    let zero = [0];
    let no_questions = framed(&fields_of(
        &[KIND_NEEDS_YOU],
        &[field(QUESTION_COUNT, &zero)],
    ));
    assert_eq!(
        PushMessage::decode(&no_questions).err(),
        Some(FormatError::Value("the question count"))
    );
}

#[test]
fn the_largest_message_fits_one_push_with_room_to_spare() {
    let key = PushKey::generate().unwrap();
    let largest = largest();
    let encoded = largest.encode().unwrap();
    assert_eq!(encoded.len(), 7 * PADDING_BLOCK);
    assert!(encoded.len() < MAX_PADDED_LEN);
    let text = largest.seal(&key).unwrap();
    assert!(text.len() <= MAX_PUSH_TEXT_LEN);
    assert!(text.len() <= SERVER_PAYLOAD_LIMIT);
    assert!(apns_body(&largest.collapse_id, &text).len() + 1000 < PUSH_SERVICE_LIMIT);
    assert!(fcm_data(&largest.collapse_id, &text).len() + 1000 < PUSH_SERVICE_LIMIT);
    assert_eq!(PushMessage::decode(&encoded).unwrap(), largest);

    // Whatever a newer computer adds within the frame still fits.
    let sealed = key.seal(&[0u8; MAX_PADDED_LEN]).unwrap();
    let text = URL_SAFE_NO_PAD.encode(sealed);
    assert!(apns_body(&largest.collapse_id, &text).len() < PUSH_SERVICE_LIMIT);
    assert!(text.len() <= SERVER_PAYLOAD_LIMIT);
}

#[test]
fn short_messages_share_one_length() {
    let mut short = approval();
    short.detail = Some(PushMessageDetail::Command {
        tool: said("Bash"),
        command: said("ls"),
        explanation: PushText::default(),
    });
    assert_eq!(short.encode().unwrap().len(), PADDING_BLOCK);
    assert_eq!(approval().encode().unwrap().len(), PADDING_BLOCK);
    assert_eq!(every_kind()[6].encode().unwrap().len(), PADDING_BLOCK);
}

#[test]
fn debug_output_leaves_out_what_the_message_says() {
    let shown = format!("{:?}", approval());
    for secret in [
        "pnpm",
        "Bash",
        "auth",
        "修正",
        "需要你",
        "request-7",
        "Qm9v",
        "0101",
    ] {
        assert!(!shown.contains(secret), "{shown}");
    }
    assert!(shown.contains("Approval"));
}

#[test]
fn the_bytes_of_one_approval_are_pinned() {
    let mut pinned = approval();
    pinned.title = said("Fix login");
    pinned.fallback = "Approve: ls".to_owned();
    pinned.detail = Some(PushMessageDetail::Command {
        tool: said("Bash"),
        command: said("ls"),
        explanation: PushText::default(),
    });
    pinned.created_at_millis = 1;
    let encoded = pinned.encode().unwrap();
    let used = PREFIX_LEN + usize::from(u16::from_be_bytes([encoded[1], encoded[2]]));
    let hex: String = encoded[..used]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    assert_eq!(hex, PINNED);
    assert!(encoded[used..].iter().all(|byte| *byte == 0));
    assert_eq!(encoded.len(), PADDING_BLOCK);
}

/// The approval in `docs/daemon-chat/push-format.md`, field by field.
const PINNED: &str = concat!(
    "0100ba",
    "01000101",
    "02001001010101010101010101010101010101",
    "03001002020202020202020202020202020202",
    "04001003030303030303030303030303030303",
    "050009466978206c6f67696e",
    "06000b417070726f76653a206c73",
    "070035",
    "3031303130313031303130313031303130313031303130313031303130313031",
    "2e516d3976617a45794d7a51314e6a63344f544178",
    "0800080000000000000001",
    "80000101",
    "810009726571756573742d37",
    "82000103",
    "84000442617368",
    "8500026c73",
);

#[test]
fn the_ring_opens_messages_under_either_key() {
    let old = PushKey::generate().unwrap();
    let new = PushKey::generate().unwrap();
    let mut ring = PushKeyRing::restore(new.clone(), None, Some(old.clone()));
    let sealed_old = approval().seal(&old).unwrap();
    assert_eq!(ring.open_message(&sealed_old).unwrap(), approval());
    assert!(ring.previous().is_some());
    let sealed_new = every_kind()[4].seal(&new).unwrap();
    assert_eq!(ring.open_message(&sealed_new).unwrap(), every_kind()[4]);
    assert!(ring.previous().is_none());
    assert!(matches!(
        ring.open_message(&sealed_old),
        Err(Error::PushRejected)
    ));
    // A message opens through the older reading as well.
    assert_eq!(
        ring.open(&approval().seal(&new).unwrap()).unwrap().kind,
        PushKind::NeedsYou
    );
}

fn field_number() -> impl Strategy<Value = u8> {
    prop_oneof![
        4 => proptest::sample::select(MESSAGE_FIELDS.to_vec()),
        1 => any::<u8>(),
    ]
}

proptest! {
    #[test]
    fn decoding_arbitrary_bytes_never_panics(bytes in proptest::collection::vec(any::<u8>(), 0..2100)) {
        let _ = PushMessage::decode(&bytes);
    }

    #[test]
    fn arbitrary_fields_never_panic_and_never_offer_more_than_they_show(
        fields in proptest::collection::btree_map(
            field_number(),
            proptest::collection::vec(any::<u8>(), 0..40),
            0..20,
        ),
        kind in prop_oneof![Just(KIND_NEEDS_YOU), any::<u8>()],
        need in 0u8..5,
    ) {
        let mut fields = fields;
        fields.insert(KIND, vec![kind]);
        if fields.contains_key(&NEED) {
            fields.insert(NEED, vec![need]);
        }
        let mut writer = Writer::with_capacity(2048);
        for (number, value) in &fields {
            writer.field(*number, value).unwrap();
        }
        let Ok(plaintext) = frame::pad(&writer.into_bytes()) else {
            return Ok(());
        };
        let _ = PushNotification::decode(&plaintext);
        if let Ok(message) = PushMessage::decode(&plaintext) {
            prop_assert_eq!(message.card.is_some(), message.kind.has_card());
            prop_assert_eq!(message.actions.within(message.ceiling()), message.actions);
            if message.actions.allow {
                let says_command = matches!(
                    &message.detail,
                    Some(PushMessageDetail::Command { command, .. }) if !command.is_cut
                );
                prop_assert!(says_command);
            }
        }
    }
}
