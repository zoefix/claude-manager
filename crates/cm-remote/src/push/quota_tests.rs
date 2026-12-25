use super::super::envelope::push_collapse_id;
use super::super::frame::{PADDING_BLOCK, PREFIX_LEN};
use super::*;
use crate::api::{NotificationKind, NotificationPrefs, PhoneCapabilities, SeenDigest};
use crate::push::{PushKind, PushNotification, PushTarget, PushTrigger};

const COMPUTER_ID: ComputerId = ComputerId::from_bytes([1; 16]);
const TAG: &str = "Qm9vazEyMzQ1Njc4OTAx";

fn prefs() -> NotificationPrefs {
    let mut prefs = NotificationPrefs::new("en");
    prefs.kinds.extend_from_slice(NotificationKind::QUOTA);
    prefs
}

fn build(trigger: PushTrigger<'_>, prefs: &NotificationPrefs) -> Option<PushMessage> {
    let capabilities = PhoneCapabilities::default();
    let target = PushTarget {
        computer: COMPUTER_ID,
        account: [2; 16],
        conversation: None,
        provider: Provider::Claude,
        title: "Work",
        collapse_tag: TAG,
        created_at_millis: 1,
        capabilities: &capabilities,
    };
    PushMessage::build(trigger, &target, prefs, |message, _| {
        match message.kind {
            PushMessageKind::QuotaReached => "5-hour limit reached",
            _ => "Usage back",
        }
        .to_owned()
    })
    .unwrap()
}

fn reached() -> PushMessage {
    build(
        PushTrigger::QuotaReached {
            window: "five_hour",
            until_millis: Some(2),
        },
        &prefs(),
    )
    .unwrap()
}

#[test]
fn a_reached_limit_names_its_window_and_reset_whatever_the_detail() {
    let mut quiet = prefs();
    quiet.is_detailed = false;
    let message = build(
        PushTrigger::QuotaReached {
            window: "seven_day_opus",
            until_millis: Some(1_800_000_000_000),
        },
        &quiet,
    )
    .unwrap();
    assert_eq!(message.kind, PushMessageKind::QuotaReached);
    assert_eq!(
        message.quota,
        Some(PushQuota::new("seven_day_opus", Some(1_800_000_000_000)))
    );
    assert_eq!(message.title.text, "Work");
    assert!(message.card.is_none() && message.detail.is_none());
    assert!(message.actions_to_offer(true).is_empty());
    let restored = build(
        PushTrigger::QuotaRestored {
            window: "five_hour",
        },
        &prefs(),
    )
    .unwrap();
    assert_eq!(restored.kind, PushMessageKind::QuotaRestored);
    assert_eq!(restored.quota, Some(PushQuota::new("five_hour", None)));
    assert_eq!(restored.collapse_id, message.collapse_id);
}

#[test]
fn each_quota_kind_can_be_turned_off_and_an_odd_window_gives_none() {
    let mut off = prefs();
    off.kinds
        .retain(|kind| *kind != NotificationKind::QuotaReached);
    let trigger = PushTrigger::QuotaReached {
        window: "five_hour",
        until_millis: None,
    };
    assert!(build(trigger, &off).is_none());
    assert!(
        build(
            PushTrigger::QuotaRestored {
                window: "five_hour"
            },
            &off
        )
        .is_some()
    );
    assert!(
        build(trigger, &NotificationPrefs::new("en")).is_none(),
        "a phone that never asked for them gets none"
    );
    for odd in ["", "Five Hour", "seven_day; rm", &"a".repeat(49)] {
        let trigger = PushTrigger::QuotaReached {
            window: odd,
            until_millis: None,
        };
        assert!(build(trigger, &prefs()).is_none(), "{odd:?}");
    }
}

#[test]
fn the_bytes_of_a_reached_limit_are_pinned() {
    let encoded = reached().encode().unwrap();
    let used = PREFIX_LEN + usize::from(u16::from_be_bytes([encoded[1], encoded[2]]));
    let hex: String = encoded[..used]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    assert_eq!(hex, PINNED);
    assert_eq!(encoded.len(), PADDING_BLOCK);
    assert_eq!(PushMessage::decode(&encoded).unwrap(), reached());
}

#[test]
fn an_older_phone_shows_the_title_and_the_line() {
    let encoded = reached().encode().unwrap();
    let older = PushNotification::decode(&encoded).unwrap();
    assert_eq!(older.kind, PushKind::Other(5));
    assert_eq!(older.title, "Work");
    assert_eq!(older.body, "5-hour limit reached");
    let restored = build(
        PushTrigger::QuotaRestored {
            window: "five_hour",
        },
        &prefs(),
    )
    .unwrap();
    let older = PushNotification::decode(&restored.encode().unwrap()).unwrap();
    assert_eq!(older.kind, PushKind::Other(6));
}

#[test]
fn both_versions_work_out_the_same_digest() {
    let message = reached();
    let as_older = PushMessage {
        kind: PushMessageKind::Other(5),
        quota: None,
        crew: None,
        ..message.clone()
    };
    assert_eq!(SeenDigest::of(&message), SeenDigest::of(&as_older));
}

#[test]
fn a_quota_belongs_to_the_quota_kinds_only() {
    let mut wrong = reached();
    wrong.kind = PushMessageKind::Finished;
    assert!(wrong.encode().is_err());
    let mut bare = reached();
    bare.quota = None;
    assert!(bare.encode().is_err());
    let mut odd = reached();
    odd.quota = Some(PushQuota::new("Five-Hour", None));
    assert!(odd.encode().is_err());
    let mut other = reached();
    other.kind = PushMessageKind::Other(6);
    other.quota = None;
    assert!(other.encode().is_err(), "6 is a kind this version names");
    // A window on another kind is left aside when read.
    let finished = PushMessage {
        kind: PushMessageKind::Finished,
        quota: None,
        crew: None,
        ..reached()
    };
    let mut bytes = finished.encode().unwrap().to_vec();
    let used = PREFIX_LEN + usize::from(u16::from_be_bytes([bytes[1], bytes[2]]));
    let extra = [0x90, 0x00, 0x03, b'a', b'b', b'c'];
    bytes.splice(used..used + extra.len(), extra);
    let total = u16::try_from(used - PREFIX_LEN + extra.len()).unwrap();
    bytes[1..3].copy_from_slice(&total.to_be_bytes());
    let read = PushMessage::decode(&bytes).unwrap();
    assert_eq!(read.kind, PushMessageKind::Finished);
    assert_eq!(read.quota, None);
    assert!(push_collapse_id(&COMPUTER_ID, TAG).is_ok());
}

/// A reached 5-hour limit, field by field.
const PINNED: &str = concat!(
    "0100a2",
    "01000105",
    "02001001010101010101010101010101010101",
    "03001002020202020202020202020202020202",
    "050004576f726b",
    "060014352d686f7572206c696d69742072656163686564",
    "070035",
    "3031303130313031303130313031303130313031303130313031303130313031",
    "2e516d3976617a45794d7a51314e6a63344f544178",
    "0800080000000000000001",
    "900009666976655f686f7572",
    "9100080000000000000002",
);
