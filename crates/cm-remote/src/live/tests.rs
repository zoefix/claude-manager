use cm_chat_proto::Provider;
use sha2::{Digest, Sha256};

use super::kdf::{hkdf_sha256, hmac_sha256};
use super::*;
use crate::error::{Error, FormatError};
use crate::pairing::ComputerId;
use crate::push::PushKey;

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn unhex(text: &str) -> Vec<u8> {
    (0..text.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&text[at..at + 2], 16).unwrap())
        .collect()
}

const PUSH: &str = "000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f";
const COMPUTER: &str = "a0a1a2a3a4a5a6a7a8a9aaabacadaeaf";
const NONCE: [u8; 12] = [
    0x40, 0x41, 0x42, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48, 0x49, 0x4a, 0x4b,
];
const JSON: &str = r#"{"v":1,"t":1765400000,"n":"MacBook Pro","p":"run","i":[{"k":"goal","s":"work","h":"整理推播設定","a":1765399000,"g":[0,2,1,0,3],"x":{"k":"command","t":"cargo test"}}],"o":0,"d":0}"#;
const STATE: &str = "AQGMrSAXQEFCQ0RFRkdISUpL2Nag0mkuqUvfN9yaGeQStIwrrD8DNbf_t9fkL2RUrJnnY1mvXGqJcZhEN4GhGVpg_9J4CbHrFhkeKtY6-9kglx4vpgblMmaTEIdJdu3lqF19m78oOcDFZ6hBHqp5zMRWO25UNGdxLQr-6NhYZaZg2F9XF8CWtkj0qQ67zyaz-qmY_xIdfGSYPvydwMcDwzKhOUyPAuEPAhe8FVbwe7Sd_dY4aPw1LiKrtvnSkZmP33bWKNKnLAu0mB69n-Mwvr7vcDf3c-HIcw2eD62c7-3Edg";

fn vector_key() -> LiveKey {
    LiveKey::derive(&PushKey::from_bytes(&unhex(PUSH)).unwrap())
}

fn computer() -> ComputerId {
    ComputerId::parse(COMPUTER).unwrap()
}

fn vector_summary() -> LiveSummary {
    LiveSummary {
        v: LIVE_VERSION,
        t: 1_765_400_000,
        n: "MacBook Pro".to_owned(),
        p: LivePhase::Run,
        i: vec![LiveItem {
            k: LiveItemKind::Goal,
            s: LiveItemState::Work,
            h: Some("整理推播設定".to_owned()),
            a: 1_765_399_000,
            g: Some([0, 2, 1, 0, 3]),
            x: Some(LiveStep {
                k: LiveStepKind::Command,
                t: Some("cargo test".to_owned()),
                m: None,
            }),
            ..LiveItem::default()
        }],
        ..LiveSummary::default()
    }
}

#[test]
fn the_test_vector_seals_byte_for_byte_and_opens() {
    let key = vector_key();
    assert_eq!(
        hex(&key.bytes_for_tests()),
        "c7f9b230e60dade66af42b2be1dfe9963741613625472c89763b9bf2acf0287d"
    );
    assert_eq!(hex(&key.id()), "8cad2017");
    assert_eq!(hex(&key.header_for_tests()), "01018cad2017");
    assert_eq!(
        hex(&key.associated_data_for_tests(computer())),
        "636d2d72656d6f7465206c6976652076310001018cad2017a0a1a2a3a4a5a6a7a8a9aaabacadaeaf"
    );
    let summary = vector_summary();
    let json = serde_json::to_string(&summary).unwrap();
    assert_eq!(json, JSON);
    assert_eq!(json.len(), 185);

    let state = key.seal_with_nonce(computer(), &summary, NONCE).unwrap();
    assert_eq!(state, STATE);
    assert_eq!(state.len(), 302);
    let sealed = base64::Engine::decode(
        &base64::engine::general_purpose::URL_SAFE_NO_PAD,
        state.as_bytes(),
    )
    .unwrap();
    assert_eq!(sealed.len(), 226);
    assert_eq!(
        hex(&sealed[sealed.len() - 16..]),
        "7037f773e1c8730d9e0fad9cefedc476"
    );
    assert_eq!(
        hex(&Sha256::digest(&sealed)),
        "716976cc634254084b83f5b96208cfdad0c554b06f50bb3d124b4a278f4fd860"
    );
    assert_eq!(key.open(computer(), STATE).unwrap(), summary);
}

#[test]
fn a_state_moved_to_another_computer_or_key_or_header_does_not_open() {
    let key = vector_key();
    let mut other = *computer().as_bytes();
    other[15] ^= 1;
    assert!(matches!(
        key.open(ComputerId::from_bytes(other), STATE),
        Err(Error::PushRejected)
    ));

    let stranger = LiveKey::derive(&PushKey::from_bytes(&[7; 32]).unwrap());
    assert!(matches!(
        stranger.open(computer(), STATE),
        Err(Error::LiveKeyMismatch)
    ));

    let sealed = base64::Engine::decode(
        &base64::engine::general_purpose::URL_SAFE_NO_PAD,
        STATE.as_bytes(),
    )
    .unwrap();
    let altered = |at: usize, value: u8| {
        let mut bytes = sealed.clone();
        bytes[at] = value;
        base64::Engine::encode(&base64::engine::general_purpose::URL_SAFE_NO_PAD, bytes)
    };
    assert!(matches!(
        key.open(computer(), &altered(0, 2)),
        Err(Error::Format(FormatError::UnsupportedVersion(2)))
    ));
    assert!(matches!(
        key.open(computer(), &altered(1, 2)),
        Err(Error::Format(FormatError::Value(_)))
    ));
    assert!(matches!(
        key.open(computer(), &altered(5, 0x18)),
        Err(Error::LiveKeyMismatch)
    ));
    let last = sealed.len() - 1;
    assert!(matches!(
        key.open(computer(), &altered(last, sealed[last] ^ 1)),
        Err(Error::PushRejected)
    ));
    assert!(key.open(computer(), &STATE[..STATE.len() - 1]).is_err());
    assert!(key.open(computer(), "AQGM").is_err());
}

#[test]
fn hmac_sha256_matches_rfc_4231() {
    let cases: [(&[u8], &[u8], &str); 3] = [
        (
            &[0x0b; 20],
            b"Hi There",
            "b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7",
        ),
        (
            b"Jefe",
            b"what do ya want for nothing?",
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843",
        ),
        (
            &[0xaa; 131],
            b"Test Using Larger Than Block-Size Key - Hash Key First",
            "60e431591ee0b67f0d8a26aacbf5b77f8e0bc6213728c5140546040f0ee37f54",
        ),
    ];
    for (key, data, mac) in cases {
        assert_eq!(hex(hmac_sha256(key, &[data]).as_slice()), mac);
        let (head, tail) = data.split_at(3);
        assert_eq!(hex(hmac_sha256(key, &[head, tail]).as_slice()), mac);
    }
}

#[test]
fn hkdf_sha256_matches_rfc_5869() {
    let mut okm = [0u8; 42];
    hkdf_sha256(
        &[0x0b; 22],
        &unhex("000102030405060708090a0b0c"),
        &unhex("f0f1f2f3f4f5f6f7f8f9"),
        &mut okm,
    );
    assert_eq!(
        hex(&okm),
        "3cb25f25faacd57a90434f64d0362f2a2d2d0a90cf1a5a4c5db02d56ecc4c5bf34007208d5b887185865"
    );
    // An empty salt is the hash length of zeros.
    let mut empty = [0u8; 32];
    let mut zeros = [0u8; 32];
    hkdf_sha256(b"ikm", &[], b"info", &mut empty);
    hkdf_sha256(b"ikm", &[0; 32], b"info", &mut zeros);
    assert_eq!(empty, zeros);
}

#[test]
fn the_same_summary_never_seals_to_the_same_state() {
    let key = vector_key();
    let summary = vector_summary();
    let first = key.seal(computer(), &summary).unwrap();
    assert_ne!(first, key.seal(computer(), &summary).unwrap());
    assert_eq!(key.open(computer(), &first).unwrap(), summary);
    assert_eq!(format!("{key:?}"), "LiveKey(..)");
}

#[test]
fn the_length_shows_only_the_blocks() {
    let key = vector_key();
    let short = LiveSummary {
        v: LIVE_VERSION,
        p: LivePhase::Done,
        ..LiveSummary::default()
    };
    let state = key.seal(computer(), &short).unwrap();
    assert_eq!(state.len(), MIN_LIVE_STATE_LEN);
    assert_eq!(key.open(computer(), &state).unwrap(), short);

    let mut longest = short.clone();
    let room = MAX_LIVE_PLAINTEXT - longest.encoded_len();
    longest.n = "n".repeat(room);
    assert_eq!(longest.encoded_len(), MAX_LIVE_PLAINTEXT);
    let state = key.seal(computer(), &longest).unwrap();
    assert_eq!(state.len(), MAX_LIVE_STATE_LEN);
    assert_eq!(key.open(computer(), &state).unwrap(), longest);

    longest.n.push('n');
    assert!(matches!(
        key.seal(computer(), &longest),
        Err(Error::TooLong { limit: 1024, .. })
    ));
}

/// Every field at its limit, its text `fill` repeated.
fn fullest(fill: &str) -> LiveSummary {
    let text = |limit: usize| fill.repeat(limit / fill.len() + 1);
    let uuid = "0f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f0";
    let item = |kind| LiveItem {
        k: kind,
        pv: Provider::Codex,
        s: LiveItemState::You,
        h: Some(text(MAX_LIVE_TITLE_LEN)),
        w: Some(text(MAX_LIVE_ACCOUNT_LEN)),
        a: u64::MAX,
        g: Some([u32::MAX; 5]),
        x: Some(LiveStep {
            k: LiveStepKind::Retrying,
            t: Some(text(MAX_LIVE_STEP_TEXT_LEN)),
            m: Some(text(MAX_LIVE_MEMBER_LEN)),
        }),
        r: Some(format!("c/{uuid}/{uuid}")),
    };
    LiveSummary {
        v: LIVE_VERSION,
        t: u64::MAX,
        n: text(MAX_LIVE_NAME_LEN),
        p: LivePhase::Asleep,
        i: vec![
            item(LiveItemKind::Goal),
            item(LiveItemKind::Chat),
            item(LiveItemKind::Goal),
        ],
        o: u16::MAX,
        d: u16::MAX,
        f: Some(text(MAX_LIVE_TITLE_LEN)),
        y: Some(LiveNeed {
            i: 0,
            k: LiveNeedKind::Approval,
            pv: Provider::Codex,
            c: Some(u8::MAX),
            w: Some(text(MAX_LIVE_MEMBER_LEN)),
            tl: Some(text(MAX_LIVE_TOOL_LEN)),
            q: Some("q".repeat(MAX_LIVE_QUESTION_LEN)),
            qc: false,
            qn: Some(u8::MAX),
            act: LIVE_ACT_ALLOW | LIVE_ACT_DENY,
            ans: Some(LiveAnswer {
                a: uuid.to_owned(),
                c: uuid.to_owned(),
                k: "k".repeat(64),
                ct: "t".repeat(31),
                s: Some("ab".repeat(16)),
            }),
        }),
    }
}

#[test]
fn an_item_names_whose_it_is_unless_it_is_claudes() {
    let item = |pv| LiveItem {
        pv,
        ..LiveItem::default()
    };
    let written = |pv| serde_json::to_value(item(pv)).unwrap();
    assert_eq!(written(Provider::Claude).get("pv"), None);
    assert_eq!(written(Provider::Codex)["pv"], "codex");
    for (read, provider) in [
        ("{}", Provider::Claude),
        (r#"{"pv":"codex"}"#, Provider::Codex),
        (r#"{"pv":"later"}"#, Provider::Unknown),
    ] {
        assert_eq!(
            serde_json::from_str::<LiveItem>(read).unwrap(),
            item(provider)
        );
    }
}

#[test]
fn a_need_names_who_asks_unless_it_is_claude() {
    let need = |pv| LiveNeed {
        pv,
        ..LiveNeed::default()
    };
    let written = |pv| serde_json::to_value(need(pv)).unwrap();
    assert_eq!(written(Provider::Claude).get("pv"), None);
    assert_eq!(written(Provider::Codex)["pv"], "codex");
    for (read, provider) in [
        ("{}", Provider::Claude),
        (r#"{"pv":"codex"}"#, Provider::Codex),
        (r#"{"pv":"later"}"#, Provider::Unknown),
    ] {
        assert_eq!(
            serde_json::from_str::<LiveNeed>(read).unwrap(),
            need(provider)
        );
    }
}

#[test]
fn every_field_at_its_limit_still_fits() {
    let key = vector_key();
    for fill in ["界", "x", "\"", "\\"] {
        let mut summary = fullest(fill);
        summary.fit();
        assert!(summary.encoded_len() <= MAX_LIVE_PLAINTEXT, "{fill}");
        let state = key.seal(computer(), &summary).unwrap();
        assert!(state.len() <= MAX_LIVE_STATE_LEN);
        assert_eq!(key.open(computer(), &state).unwrap(), summary);
        assert!(!summary.i.is_empty(), "{fill}: the first item stays");
        for item in &summary.i {
            assert!(
                item.h
                    .as_ref()
                    .is_none_or(|h| h.len() <= MAX_LIVE_TITLE_LEN)
            );
        }
    }
}

#[test]
fn what_is_left_out_goes_in_the_formats_order() {
    let mut summary = fullest("界");
    summary.fit();
    // The other items' words went, then the items themselves, then the last title done, then
    // the need's words; the first item's own title was not needed.
    assert_eq!(summary.i.len(), 1);
    assert_eq!(summary.o, u16::MAX);
    let first = &summary.i[0];
    assert!(first.h.is_some() && first.w.is_some());
    assert!(first.x.as_ref().is_some_and(|x| x.t.is_some()));
    assert_eq!(summary.f, None);
    let need = summary.y.as_ref().unwrap();
    assert_eq!(need.pv, Provider::Codex, "who asks is never left out");
    assert_eq!((need.q.as_ref(), need.tl.as_ref()), (None, None));
    assert_eq!(need.act, LIVE_ACT_DENY, "允許 goes with the command");
    let answer = need.ans.as_ref().unwrap();
    assert_eq!(answer.s, None);
    assert_eq!(answer.k.len(), 64);
}

#[test]
fn a_little_too_long_loses_only_the_other_items_step_words() {
    let base = |filler: usize| {
        let item = |kind| LiveItem {
            k: kind,
            s: LiveItemState::Work,
            h: Some("h".repeat(MAX_LIVE_TITLE_LEN)),
            w: Some("w".repeat(MAX_LIVE_ACCOUNT_LEN)),
            a: 1_765_399_000,
            x: Some(LiveStep {
                k: LiveStepKind::Command,
                t: Some("t".repeat(MAX_LIVE_STEP_TEXT_LEN)),
                m: Some("m".repeat(MAX_LIVE_MEMBER_LEN)),
            }),
            ..LiveItem::default()
        };
        LiveSummary {
            v: LIVE_VERSION,
            t: 1_765_400_000,
            n: "n".repeat(MAX_LIVE_NAME_LEN),
            i: vec![
                item(LiveItemKind::Goal),
                item(LiveItemKind::Chat),
                item(LiveItemKind::Chat),
            ],
            y: Some(LiveNeed {
                k: LiveNeedKind::Question,
                q: Some("q".repeat(filler)),
                qn: Some(1),
                ..LiveNeed::default()
            }),
            ..LiveSummary::default()
        }
    };
    // Grow the question until the summary is just too long.
    let filler = (0..=MAX_LIVE_QUESTION_LEN)
        .find(|filler| base(*filler).encoded_len() > MAX_LIVE_PLAINTEXT)
        .expect("a question that tips it over");
    let mut summary = base(filler);
    assert_eq!(summary.encoded_len(), MAX_LIVE_PLAINTEXT + 1);
    summary.fit();
    assert!(summary.encoded_len() <= MAX_LIVE_PLAINTEXT);
    assert_eq!(summary.i.len(), 3);
    assert!(summary.i[0].x.as_ref().unwrap().t.is_some());
    for item in &summary.i[1..] {
        let step = item.x.as_ref().unwrap();
        assert!(step.t.is_none() && step.m.is_some() && item.w.is_some());
    }
    assert_eq!(summary.y.unwrap().q.unwrap().len(), filler);
}

#[test]
fn allowing_needs_the_whole_command() {
    let need = |q: Option<String>, qc: bool| {
        let mut summary = vector_summary();
        summary.y = Some(LiveNeed {
            q,
            qc,
            act: LIVE_ACT_ALLOW | LIVE_ACT_DENY,
            ans: Some(LiveAnswer {
                s: Some("ab".repeat(16)),
                ..LiveAnswer::default()
            }),
            ..LiveNeed::default()
        });
        summary.fit();
        summary.y.unwrap()
    };
    let whole = need(Some("ls".to_owned()), false);
    assert_eq!(whole.act, LIVE_ACT_ALLOW | LIVE_ACT_DENY);
    assert!(whole.ans.unwrap().s.is_some());
    for cut in [
        need(Some("x".repeat(MAX_LIVE_QUESTION_LEN + 1)), false),
        need(Some("ls".to_owned()), true),
        need(None, false),
    ] {
        assert_eq!(cut.act, LIVE_ACT_DENY);
        assert_eq!(cut.ans.unwrap().s, None);
    }
    let long = need(Some("x".repeat(MAX_LIVE_QUESTION_LEN + 1)), false);
    assert!(long.qc);
    assert_eq!(
        long.q.unwrap().len(),
        MAX_LIVE_QUESTION_LEN,
        "cut without a mark"
    );
}

#[test]
fn the_writer_uses_only_the_formats_keys() {
    let mut summary = fullest("x");
    summary.y.as_mut().unwrap().q = Some("ls".to_owned());
    let json: serde_json::Value = serde_json::to_value(&summary).unwrap();
    let keys = |value: &serde_json::Value| -> Vec<String> {
        value.as_object().unwrap().keys().cloned().collect()
    };
    let allowed = |value: &serde_json::Value, names: &[&str]| {
        for key in keys(value) {
            assert!(names.contains(&key.as_str()), "{key}");
        }
    };
    allowed(&json, &["v", "t", "n", "p", "i", "o", "d", "f", "y"]);
    for item in json["i"].as_array().unwrap() {
        allowed(item, &["k", "pv", "s", "a", "h", "w", "g", "x", "r"]);
        allowed(&item["x"], &["k", "t", "m"]);
    }
    allowed(
        &json["y"],
        &[
            "i", "k", "pv", "c", "w", "tl", "q", "qc", "qn", "act", "ans",
        ],
    );
    allowed(&json["y"]["ans"], &["a", "c", "k", "ct", "s"]);
    // A reader takes what a newer computer adds.
    let newer = r#"{"v":1,"t":1,"n":"M","p":"run","i":[],"o":0,"d":0,"z":true}"#;
    let read: LiveSummary = serde_json::from_str(newer).unwrap();
    assert_eq!(read.n, "M");
}
