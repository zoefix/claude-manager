use cm_chat_proto::{Card, CardAsk, CardState, Provider, Question};
use pretty_assertions::assert_eq;
use proptest::prelude::*;
use serde_json::json;

use super::*;
use crate::api::{NotificationPrefs, PhoneCapabilities, SeenDigest};
use crate::codec::{Reader, Writer};
use crate::pairing::ComputerId;
use crate::push::fields::WORDS;
use crate::push::frame::{self, MAX_PADDED_LEN};
use crate::push::limits::MAX_COMMAND_LEN;
use crate::push::{
    PushActions, PushKey, PushKeyRing, PushMessage, PushMessageKind, PushNotification, PushTarget,
    PushText, PushTrigger,
};

const WITHOUT_LIMITS: &str = "这条命令被 Codex 自己的限制挡住了，没有跑成。这次会不受限制地再跑一次：能改这个账号能改的任何文件，也能联网。";

fn line(code: &str, params: Value, text: &str) -> CardWords {
    CardWords {
        code: Some(code.to_owned()).filter(|code| !code.is_empty()),
        params: serde_json::from_value(params).expect("an object"),
        text: text.to_owned(),
        place: None,
    }
}

fn reason(said: &str) -> CardWords {
    let text = format!("Codex 说：「{said}」");
    line("codex_card_reason", json!({ "reason": said }), &text)
}

/// A command that was stopped once, and what a tool says of itself, which has no code.
fn retry() -> Vec<CardWords> {
    vec![
        line("codex_card_outside_sandbox", json!({}), WITHOUT_LIMITS),
        reason("command failed; retry without sandbox?"),
        line("", json!({}), "Saves one note."),
    ]
}

/// The approval of `detail` that `words` explain.
fn approval(detail: &str, words: Vec<CardWords>) -> Card {
    let said = words.iter().filter(|word| word.place.is_none());
    let said: Vec<&str> = said.map(|word| word.text.as_str()).collect();
    Card {
        ask: CardAsk::Permission {
            tool: "Bash".to_owned(),
            subject: String::new(),
            description: Some(said.join("\n")).filter(|text| !text.is_empty()),
            options: Vec::new(),
            detail: Some(detail.to_owned()),
            detail_total: None,
        },
        state: CardState::Pending,
        words,
    }
}

fn notified_with(card: &Card, is_detailed: bool) -> PushMessage {
    let capabilities = PhoneCapabilities::default();
    let target = PushTarget {
        computer: ComputerId::from_bytes([1; 16]),
        account: [2; 16],
        conversation: Some([3; 16]),
        provider: Provider::Codex,
        title: "Fix login",
        collapse_tag: "Qm9vazEyMzQ1Njc4OTAx",
        created_at_millis: 1,
        capabilities: &capabilities,
    };
    let prefs = NotificationPrefs {
        is_detailed,
        ..NotificationPrefs::new("en")
    };
    let trigger = PushTrigger::Card {
        id: "request-7",
        card,
    };
    let built = PushMessage::build(trigger, &target, &prefs, |_, _| "Codex asks".to_owned());
    built.unwrap().unwrap()
}

fn notified(card: &Card) -> PushMessage {
    notified_with(card, true)
}

fn command_of(message: &PushMessage) -> &PushText {
    match &message.detail {
        Some(PushMessageDetail::Command { command, .. }) => command,
        other => panic!("not a command: {other:?}"),
    }
}

fn explanation_of(message: &PushMessage) -> &PushText {
    match &message.detail {
        Some(PushMessageDetail::Command { explanation, .. }) => explanation,
        other => panic!("not a command: {other:?}"),
    }
}

/// What the phone reads of `message`.
fn read(message: &PushMessage) -> PushMessage {
    let key = PushKey::generate().unwrap();
    let sealed = message.seal(&key).unwrap();
    PushKeyRing::new(key).open_message(&sealed).unwrap()
}

#[test]
fn what_a_card_says_goes_along_by_its_codes() {
    let message = notified(&approval("pnpm test", retry()));
    assert_eq!(message.words, retry());
    assert_eq!(read(&message), message);
    // They change nothing of what may be answered, nor what the answer is checked against.
    let bare = Card {
        words: Vec::new(),
        ..approval("pnpm test", retry())
    };
    let without = notified(&bare);
    assert_eq!(without.words, []);
    assert_eq!((message.actions.allow, message.actions.deny), (true, true));
    assert_eq!(message.actions, without.actions);
    assert_eq!(SeenDigest::of(&message), SeenDigest::of(&without));
    let older = PushNotification::decode(&message.encode().unwrap()).unwrap();
    assert_eq!(
        (older.title.as_str(), older.body.as_str()),
        ("Fix login", "Codex asks")
    );
}

#[test]
fn nothing_is_said_by_codes_of_what_is_not_shown() {
    let card = approval("pnpm test", retry());
    let message = notified_with(&card, false);
    assert_eq!(
        (&message.detail, message.words.as_slice()),
        (&None, [].as_slice())
    );
    let bare = Card {
        words: Vec::new(),
        ..card
    };
    let as_ever = notified_with(&bare, false);
    assert_eq!(message.encode().unwrap(), as_ever.encode().unwrap());
}

#[test]
fn each_line_is_sealed_as_its_code_its_values_and_where_it_ends() {
    let words = vec![reason("Why"), line("", json!({}), "It ends.")];
    let message = notified(&approval("ls", words));
    let sealed = sealed(&message.words, message.detail.as_ref()).unwrap();
    assert_eq!(
        String::from_utf8(sealed).unwrap(),
        r#"[{"c":"codex_card_reason","p":{"reason":"Why"},"e":21},{"e":30}]"#
    );
}

#[test]
fn the_codes_go_where_there_is_no_room_and_the_sentences_stay() {
    let command = "x".repeat(MAX_COMMAND_LEN);
    let mut had_room = Vec::new();
    for length in (0..1000).step_by(9) {
        let card = approval(&command, vec![reason(&"y".repeat(length))]);
        let message = notified(&card);
        let encoded = message.encode().unwrap();
        assert!(encoded.len() <= MAX_PADDED_LEN, "{length}");
        assert_eq!(read(&message), message, "{length}");
        let bare = Card {
            words: Vec::new(),
            ..card
        };
        assert_eq!(message.detail, notified(&bare).detail, "{length}");
        let is_allowed = !message.words.is_empty() && !explanation_of(&message).is_cut;
        assert_eq!(message.actions.allow, is_allowed, "{length}");
        had_room.push(!message.words.is_empty());
    }
    assert!(had_room[0]);
    assert!(had_room.contains(&false));
    assert!(had_room.is_sorted_by(|before, after| before >= after));
}

/// Somebody who reads it by its codes is not asked to allow what they cannot read.
#[test]
fn allow_goes_with_the_codes() {
    // Quotes take twice the room among the codes.
    let card = approval(
        &"x".repeat(MAX_COMMAND_LEN),
        vec![reason(&"\"".repeat(480))],
    );
    let message = notified(&card);
    assert!(!command_of(&message).is_cut && !explanation_of(&message).is_cut);
    assert_eq!(message.words, []);
    assert_eq!((message.actions.allow, message.actions.deny), (false, true));
    assert_eq!(read(&message), message);
    let bare = Card {
        words: Vec::new(),
        ..card
    };
    let without = notified(&bare);
    assert!(without.actions.allow, "an older app is asked as ever");
    assert_eq!(message.detail, without.detail);
}

#[test]
fn a_sentence_that_was_cut_is_whole_by_its_code() {
    let rule = line(
        "codex_card_rule_prefix",
        json!({ "command": "pnpm install" }),
        &"如果选「始终允许」".repeat(20),
    );
    let last = line("codex_card_later", json!({}), "以后才有的一句。");
    let words = [retry(), vec![rule.clone(), last]].concat();
    let message = notified(&approval("pnpm install", words.clone()));
    assert_eq!(read(&message), message);
    assert!(!message.actions.allow, "not beside less than all of it");
    let coded = |words: &[CardWords]| -> Vec<_> {
        let lines = words.iter();
        lines
            .map(|word| (word.code.clone(), word.params.clone()))
            .collect()
    };
    assert_eq!(coded(&message.words), coded(&words));
    assert_eq!(&message.words[..3], retry());
    let begun = &message.words[3].text;
    assert!(!begun.is_empty() && begun.len() < rule.text.len());
    assert!(rule.text.starts_with(begun.as_str()));
    assert_eq!(message.words[4].text, "");
}

#[test]
fn the_line_that_is_the_command_is_told_as_such() {
    let files = CardWords {
        place: Some(CardPlace::Subject),
        ..line(
            "codex_card_files",
            json!({ "files": ["1.txt", "2.txt", "3.txt", "4.txt", "5.txt"], "count": 7 }),
            "1.txt、2.txt、3.txt、4.txt、5.txt 等 7 个文件",
        )
    };
    let added = CardWords {
        place: Some(CardPlace::Detail),
        ..line(
            "codex_card_file_added",
            json!({ "path": "/work/1.txt" }),
            "/work/1.txt\n（新文件）",
        )
    };
    let detail = format!("{}\n\n{}\n+one", files.text, added.text);
    for said in [Vec::new(), vec![reason("Why")]] {
        let words = [said.clone(), vec![files.clone(), added.clone()]].concat();
        let message = notified(&approval(&detail, words));
        assert_eq!(message.words, [said, vec![files.clone()]].concat());
        assert_eq!(read(&message), message);
    }
    // Elsewhere it is no line of the notification's.
    let message = notified(&approval("ls", vec![files, reason("Why")]));
    assert_eq!(message.words, [reason("Why")]);
}

/// A question of `text`, on a card with `words`.
fn question(text: &str, words: Vec<CardWords>) -> Card {
    let question = Question {
        text: text.to_owned(),
        header: None,
        options: Vec::new(),
        is_multi: false,
        is_secret: false,
    };
    Card {
        ask: CardAsk::Question {
            questions: vec![question],
            is_in_passing: false,
        },
        state: CardState::Pending,
        words,
    }
}

#[test]
fn a_question_begins_with_who_asks_it() {
    let asks = line(
        "codex_card_asks",
        json!({ "agent": "Ada" }),
        "子代理「Ada」问：",
    );
    let message = notified(&question(
        "子代理「Ada」问：Which port?",
        vec![asks.clone()],
    ));
    assert_eq!(message.words, [asks]);
    assert_eq!(read(&message), message);
}

#[test]
fn what_a_card_says_of_its_options_is_not_a_notifications() {
    let asks = line("a_card_asks", json!({ "count": 10 }), "还要继续吗？");
    let go_on = line("a_card_goes_on", json!({}), "继续");
    let message = notified(&question("还要继续吗？", vec![asks.clone(), go_on.clone()]));
    assert_eq!(message.words, std::slice::from_ref(&asks));
    assert_eq!(read(&message), message);
    let message = notified(&question("还要继续吗？", vec![go_on.clone(), asks.clone()]));
    assert_eq!(message.words, [asks]);
    // Nor does one that was cut go on with them.
    let long = line("a_card_asks", json!({}), &"还要继续吗？".repeat(100));
    let message = notified(&question(&long.text, vec![long.clone(), go_on]));
    assert_eq!(message.words.len(), 1);
    assert_eq!(message.words[0].code, long.code);
    assert!(!message.words[0].text.is_empty() && long.text.starts_with(&message.words[0].text));
    assert_eq!(read(&message), message);
}

#[test]
fn what_could_disguise_a_value_is_cleaned_out_of_it() {
    let said = line(
        "codex_card_types",
        json!({ "command": "rm \u{202E}fdp\n.txt", "files": ["a\u{7}b"], "count": 2 }),
        "Codex 要往开着的终端（rm \u{202E}fdp\n.txt）里打字。",
    );
    let message = notified(&approval("ls", vec![said]));
    assert_eq!(
        message.words,
        [line(
            "codex_card_types",
            json!({ "command": "rm fdp .txt", "files": ["ab"], "count": 2 }),
            "Codex 要往开着的终端（rm fdp .txt）里打字。",
        )]
    );
    assert_eq!(read(&message), message);
}

/// `message` as the phone reads it with `value` in the place of its words.
fn read_with(message: &PushMessage, value: &[u8]) -> PushMessage {
    let bare = PushMessage {
        words: Vec::new(),
        ..message.clone()
    };
    let encoded = bare.encode().unwrap();
    let mut before = Reader::new(frame::unpad(&encoded).unwrap());
    let mut fields = Writer::with_capacity(MAX_PADDED_LEN);
    let mut is_written = false;
    while before.remaining() > 0 {
        let number = before.u8().unwrap();
        let length = usize::from(before.u16().unwrap());
        if number > WORDS && !is_written {
            fields.field(WORDS, value).unwrap();
            is_written = true;
        }
        fields.field(number, before.take(length).unwrap()).unwrap();
    }
    assert!(is_written);
    PushMessage::decode(&frame::pad(&fields.into_bytes()).unwrap()).unwrap()
}

#[test]
fn what_a_phone_cannot_read_leaves_the_sentence() {
    let message = notified(&approval("ls", vec![reason("Why"), reason("Why not")]));
    let whole =
        r#"[{"c":"codex_card_reason","p":{"reason":"Why"},"e":21},{"c":"later","e":47,"z":1}]"#;
    let codes = |message: &PushMessage| -> Vec<Option<String>> {
        let words = message.words.iter();
        words.map(|word| word.code.clone()).collect()
    };
    let known = read_with(&message, whole.as_bytes());
    assert_eq!(
        codes(&known),
        [
            Some("codex_card_reason".to_owned()),
            Some("later".to_owned())
        ]
    );
    assert_eq!(
        known.words[1].text, message.words[1].text,
        "for a code it does not know"
    );

    let bare = PushMessage {
        words: Vec::new(),
        ..message.clone()
    };
    for unreadable in [
        "",
        "[",
        "{}",
        "[]",
        r#"[{"c":"codex_card_reason"}]"#,
        // Not at the end of a character, past the end, and backwards.
        r#"[{"c":"a","e":7},{"c":"b","e":47}]"#,
        r#"[{"c":"a","e":21},{"c":"b","e":48}]"#,
        r#"[{"c":"a","e":47},{"c":"b","e":21}]"#,
        // Something is said that no line says.
        r#"[{"c":"codex_card_reason","p":{"reason":"Why"},"e":21}]"#,
        r#"[{"c":"a","p":{"reason":"\u202e"},"e":47}]"#,
        r#"[{"c":"a","p":{"files":["\n"]},"e":47}]"#,
    ] {
        assert_eq!(
            read_with(&message, unreadable.as_bytes()),
            bare,
            "{unreadable}"
        );
    }
}

#[test]
fn words_that_are_not_in_the_detail_are_never_sent() {
    let message = notified(&approval("ls", vec![reason("Why")]));
    let odd = |words: Vec<CardWords>, detail: Option<PushMessageDetail>| PushMessage {
        words,
        detail,
        actions: PushActions::NONE,
        ..message.clone()
    };
    let subject = CardWords {
        place: Some(CardPlace::Subject),
        ..reason("Why")
    };
    for odd in [
        odd(vec![reason("Because")], message.detail.clone()),
        odd(vec![reason("Why"), reason("Why")], message.detail.clone()),
        odd(vec![subject], message.detail.clone()),
        odd(vec![reason("Why")], None),
    ] {
        assert!(odd.encode().is_err());
    }
    // A card whose description is not what its lines say is told by its description alone.
    let mut other = approval("ls", vec![reason("Why")]);
    if let CardAsk::Permission { description, .. } = &mut other.ask {
        *description = Some("Something else, and more".to_owned());
    }
    let message = notified(&other);
    assert_eq!(message.words, []);
    assert_eq!(message.kind, PushMessageKind::Approval);
    assert_eq!((message.actions.allow, message.actions.deny), (false, true));
}

proptest! {
    #[test]
    fn whatever_the_lines_say_is_read_back_line_by_line(
        lines in proptest::collection::vec(
            proptest::collection::vec(any::<char>(), 0..20),
            0..5,
        ),
    ) {
        let lines: Vec<String> = lines.into_iter().map(String::from_iter).collect();
        let words = lines.iter().map(|text| line("codex_card_reason", json!({ "reason": text }), text));
        let message = notified(&approval("ls", words.collect()));
        prop_assert_eq!(&read(&message), &message);
        let said: Vec<&str> = message.words.iter().map(|word| word.text.as_str()).collect();
        let cleaned: Vec<String> = lines.iter().map(|text| cleaned_text(text)).collect();
        prop_assert_eq!(said, cleaned);
    }
}
