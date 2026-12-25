//! What a phone of the second contract version may do in a conversation (`remote.md`, 第二期
//! 契約, P2), as the computer checks it when the work runs: slash commands, the effort, sending
//! again, dropping a waiting message, skipping a card whole, and what the session was given.

use cm_chat_proto::{
    Capability, CardState, ChatRef, InstanceId, Question, QuestionOption, SendWhen,
};
use cm_remote::api::{BusyReason, Granted, PhoneCapability, PhoneFeature};

use super::super::chats::{QueuedWhole, WaitingCard};
use super::super::given::TERMINAL_MENU;
use super::super::slash;
use super::*;
use crate::remote::testing::chats::live;

fn full() -> PhoneCapabilities {
    PhoneCapabilities::default().with(PhoneCapability::FullAccess)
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

fn send(text: &str) -> ChatAction {
    ChatAction::Send {
        text: text.to_owned(),
        images: Vec::new(),
        when: SendWhen::Queue,
    }
}

fn terminal_menu() -> Result<(), ApiError> {
    Err(unsupported(TERMINAL_MENU))
}

fn check(
    capabilities: &PhoneCapabilities,
    state: &ChatState,
    action: ChatAction,
) -> Result<(), ApiError> {
    check_command(capabilities, Some(state), None, None, &command(action))
}

/// Everything a session of the second contract version may be given.
fn all_given() -> Granted {
    Granted::new(Capability::PHONE, Capability::PHONE, &[], &[])
}

#[test]
fn every_screen_of_the_terminal_is_refused_and_every_other_command_goes() {
    let state = live(PermissionModeId::Default);
    let screens = slash::terminal_screens();
    assert_eq!(screens.len(), 42);
    for screen in &screens {
        for text in [
            format!("/{screen}"),
            format!("/{screen} with words"),
            format!("  /{}", screen.to_uppercase()),
        ] {
            assert_eq!(
                check(&full(), &state, send(&text)),
                terminal_menu(),
                "{text}"
            );
            assert_eq!(check_slash(&text), terminal_menu(), "{text}");
        }
    }
    for text in ["/export", "/goal ", "/FAST", "/usage week"] {
        assert_eq!(
            check(&full(), &state, send(text)),
            terminal_menu(),
            "{text}"
        );
        assert_eq!(check_slash(text), terminal_menu(), "{text}");
    }
    for text in [
        "/export notes.md",
        "/goal ship it",
        "/fast on",
        "/compact keep the plan",
        "/review",
        "/clear",
        "/context",
        "/usage",
        "/effort high",
        "/model opus",
        "/some-skill",
    ] {
        assert_eq!(check(&full(), &state, send(text)), Ok(()), "{text}");
        assert_eq!(check_slash(text), Ok(()), "{text}");
    }
    assert_eq!(check_slash("fix the /config page"), Ok(()));
}

/// Claude Code's own list says nothing of a conversation with Codex, which has no screens: what
/// is no command there is a message.
#[test]
fn no_command_opens_a_screen_of_codexs() {
    let mut state = live(PermissionModeId::Default);
    state.provider = Provider::Codex;
    for text in ["/config", "/review", "/nothing of ours", "go on"] {
        assert_eq!(check(&full(), &state, send(text)), Ok(()), "{text}");
        assert_eq!(check_message(Provider::Codex, text), Ok(()), "{text}");
    }
    assert_eq!(
        check(&PhoneCapabilities::default(), &state, send("/review")),
        Err(ApiError::NotAllowed {
            capability: PhoneCapability::FullAccess
        })
    );
    assert_eq!(check_message(Provider::Claude, "/config"), terminal_menu());
}

#[test]
fn a_slash_command_needs_all_four_switches_wherever_the_conversation_stands() {
    for mode in [PermissionModeId::Default, PermissionModeId::Plan] {
        let state = live(mode);
        assert_eq!(
            check(&PhoneCapabilities::default(), &state, send("/compact")),
            Err(ApiError::NotAllowed {
                capability: PhoneCapability::FullAccess
            }),
            "{mode:?}"
        );
        assert_eq!(
            check(&PhoneCapabilities::default(), &state, send("go on")),
            Ok(())
        );
    }
}

#[test]
fn the_effort_is_one_the_conversation_offers_and_needs_full_access() {
    let mut state = live(PermissionModeId::Default);
    state.controls.efforts = vec!["low".to_owned(), "high".to_owned()];
    let effort = |level: &str| ChatAction::SetEffort {
        level: level.to_owned(),
    };
    assert_eq!(check(&full(), &state, effort("high")), Ok(()));
    assert_eq!(
        check(&full(), &state, effort("max")),
        Err(unsupported("effort"))
    );
    assert_eq!(
        check(&PhoneCapabilities::default(), &state, effort("high")),
        Err(ApiError::NotAllowed {
            capability: PhoneCapability::FullAccess
        })
    );
    assert!(check_command(&full(), None, None, None, &command(effort("high"))).is_err());
}

#[test]
fn sending_again_and_dropping_a_waiting_message_need_the_switch_to_send_and_the_message() {
    let mut state = live(PermissionModeId::Default);
    state.queued = vec![QueuedWhole {
        id: "q1".to_owned(),
        text: "later".to_owned(),
        images: Vec::new(),
    }];
    let sends = PhoneCapabilities::of(&[PhoneCapability::View, PhoneCapability::Send]);
    let drop_it = |entry: &str| ChatAction::Unqueue {
        entry: entry.to_owned(),
        is_back_to_box: false,
    };
    assert_eq!(check(&sends, &state, ChatAction::Retry), Ok(()));
    assert_eq!(check(&sends, &state, drop_it("q1")), Ok(()));
    assert_eq!(
        check(&sends, &state, drop_it("q9")),
        Err(ApiError::NotFound {
            what: Missing::Item
        })
    );
    let viewer = PhoneCapabilities::of(&[PhoneCapability::View]);
    for action in [ChatAction::Retry, drop_it("q1")] {
        assert_eq!(
            check(&viewer, &state, action),
            Err(ApiError::NotAllowed {
                capability: PhoneCapability::Send
            })
        );
    }
    // Where Claude acts without asking, keeping it going needs full access.
    let bypass = live(PermissionModeId::Bypass);
    assert!(check(&sends, &bypass, ChatAction::Retry).is_err());
    assert!(check_command(&sends, None, None, None, &command(ChatAction::Retry)).is_err());
}

const TOKENS: [&str; 2] = ["The old one", "A new one"];

fn asks_for_a_token(is_secret: bool, options: &[&str]) -> WaitingCard {
    WaitingCard {
        id: "request-4".to_owned(),
        card: Card {
            ask: CardAsk::Question {
                questions: vec![Question {
                    text: "Which token?".to_owned(),
                    header: None,
                    options: options
                        .iter()
                        .map(|label| QuestionOption {
                            label: (*label).to_owned(),
                            description: None,
                        })
                        .collect(),
                    is_multi: false,
                    is_secret,
                }],
                is_in_passing: false,
            },
            state: CardState::Pending,
            words: Vec::new(),
        },
        since: None,
    }
}

/// Only a session given `codex` is of a phone that hides a secret as it is typed, and has a box
/// for the person's own words where a question has no options.
#[test]
fn a_secret_and_a_question_without_options_are_answered_from_a_phone_that_knows_codex() {
    let given = |features: &[PhoneFeature]| Granted::new(&[], &[], features, features);
    let (older, newer) = (given(&[PhoneFeature::Crew4]), given(&[PhoneFeature::Codex]));
    let plain = asks_for_a_token(false, &TOKENS);
    assert_eq!(check_card(&older, &plain.card.ask), Ok(()));
    for asked in [
        asks_for_a_token(true, &TOKENS),
        asks_for_a_token(true, &[]),
        asks_for_a_token(false, &[]),
    ] {
        assert_eq!(
            check_card(&older, &asked.card.ask),
            Err(unsupported("card"))
        );
        assert_eq!(check_card(&newer, &asked.card.ask), Ok(()));
        its_answer_is_checked(asked);
    }
}

/// An app without `codex` told the person that Claude gets their words, and shows no conversation
/// to be with another: none that they wrote go to Codex from there, on a card either, and none
/// that wait there come back to be changed. It says of `inTerminal` that this is done at the
/// computer.
#[test]
fn only_a_phone_that_knows_codex_sends_it_the_persons_own_words() {
    let answer = |answer: CardAnswer| ChatAction::Answer {
        card: "request-4".to_owned(),
        answer,
    };
    let decides = |decision: PermissionDecision, note: Option<&str>| {
        answer(CardAnswer::Permission {
            decision,
            option: None,
            note: note.map(str::to_owned),
        })
    };
    let picks = |other: Option<&str>| {
        let picked = QuestionAnswer {
            labels: vec![TOKENS[0].to_owned()],
            other: other.map(str::to_owned),
        };
        answer(CardAnswer::Question {
            answers: vec![picked],
            is_skipped: false,
        })
    };
    let plans = |note: &str| {
        let note = note.to_owned();
        answer(CardAnswer::Plan {
            decision: PlanDecision::KeepPlanning { note },
        })
    };
    let at_the_computer = ApiError::Busy {
        reason: BusyReason::InTerminal,
    };
    let deny = PermissionDecision::Deny;
    let unqueue = |is_back_to_box: bool| ChatAction::Unqueue {
        entry: "q-1".to_owned(),
        is_back_to_box,
    };
    let written = [
        (send("go on"), at_the_computer.clone()),
        (unqueue(true), at_the_computer.clone()),
        (send("/compact"), at_the_computer),
        (decides(deny, Some("not now")), unsupported("card")),
        (picks(Some("neither")), unsupported("card")),
        (plans("start with the tests"), unsupported("card")),
    ];
    let picked = [
        decides(PermissionDecision::Allow, None),
        decides(deny, None),
        decides(deny, Some("  ")),
        picks(None),
        picks(Some("")),
        plans(""),
        unqueue(false),
        ChatAction::Stop,
        ChatAction::Retry,
    ];
    let given = |features: &[PhoneFeature]| Granted::new(&[], &[], features, features);
    let (older, newer) = (given(&[PhoneFeature::Crew4]), given(&[PhoneFeature::Codex]));
    for (action, refused) in written {
        assert_eq!(check_words(&older, Provider::Claude, &action), Ok(()));
        assert_eq!(check_words(&newer, Provider::Codex, &action), Ok(()));
        let told = check_words(&older, Provider::Codex, &action);
        assert_eq!(told, Err(refused));
    }
    for action in &picked {
        assert_eq!(check_words(&older, Provider::Codex, action), Ok(()));
    }
}

fn its_answer_is_checked(asked: WaitingCard) {
    let mut state = live(PermissionModeId::Default);
    state.provider = Provider::Codex;
    state.cards = vec![asked];
    let said = |other: &str| ChatAction::Answer {
        card: "request-4".to_owned(),
        answer: CardAnswer::Question {
            answers: vec![QuestionAnswer {
                labels: Vec::new(),
                other: Some(other.to_owned()),
            }],
            is_skipped: false,
        },
    };
    let answers = PhoneCapabilities::of(&[PhoneCapability::View, PhoneCapability::Answer]);
    assert_eq!(check(&answers, &state, said("open sesame")), Ok(()));
    assert_eq!(
        check(&answers, &state, said(" ")),
        Err(invalid("answers")),
        "an answer all the same"
    );
}

/// Claude Code's own questions have two to four options, and its engine takes no other.
#[test]
fn a_question_of_claudes_without_options_is_left_to_the_computer() {
    let mut state = live(PermissionModeId::Default);
    state.cards = vec![asks_for_a_token(false, &[])];
    let said = ChatAction::Answer {
        card: "request-4".to_owned(),
        answer: CardAnswer::Question {
            answers: vec![QuestionAnswer {
                labels: Vec::new(),
                other: Some("open sesame".to_owned()),
            }],
            is_skipped: false,
        },
    };
    assert_eq!(check(&full(), &state, said), Err(unsupported("card")));
}

#[test]
fn a_card_of_codexs_has_no_terminal_to_go_to() {
    let mut state = live(PermissionModeId::Default);
    state.cards = vec![asks_for_a_token(false, &TOKENS)];
    let every_switch = full().with(PhoneCapability::ChatTerminal);
    let to_the_terminal = || ChatAction::Answer {
        card: "request-4".to_owned(),
        answer: CardAnswer::Terminal,
    };
    assert_eq!(check(&every_switch, &state, to_the_terminal()), Ok(()));
    state.provider = Provider::Codex;
    assert_eq!(
        check(&every_switch, &state, to_the_terminal()),
        Err(unsupported(NOT_HOSTED))
    );
}

#[test]
fn a_question_card_is_skipped_whole_with_the_switch_to_answer() {
    let mut state = live(PermissionModeId::Default);
    state.cards = vec![WaitingCard {
        id: "request-3".to_owned(),
        card: Card {
            ask: CardAsk::Question {
                questions: vec![Question {
                    text: "Which one?".to_owned(),
                    header: None,
                    options: ["A", "B"]
                        .into_iter()
                        .map(|label| QuestionOption {
                            label: label.to_owned(),
                            description: None,
                        })
                        .collect(),
                    is_multi: false,
                    is_secret: false,
                }],
                is_in_passing: false,
            },
            state: CardState::Pending,
            words: Vec::new(),
        },
        since: None,
    }];
    let skip = ChatAction::Answer {
        card: "request-3".to_owned(),
        answer: CardAnswer::Question {
            answers: Vec::new(),
            is_skipped: true,
        },
    };
    let answers = PhoneCapabilities::of(&[PhoneCapability::View, PhoneCapability::Answer]);
    assert_eq!(check(&answers, &state, skip.clone()), Ok(()));
    let sends = PhoneCapabilities::of(&[PhoneCapability::View, PhoneCapability::Send]);
    assert_eq!(
        check(&sends, &state, skip),
        Err(ApiError::NotAllowed {
            capability: PhoneCapability::Answer
        })
    );
}

#[test]
fn what_the_session_was_not_given_is_refused_as_the_work_runs() {
    let skip = ChatAction::Answer {
        card: "c".to_owned(),
        answer: CardAnswer::Question {
            answers: Vec::new(),
            is_skipped: true,
        },
    };
    let cases = [
        (send("/compact"), "slashCommands"),
        (
            ChatAction::SetEffort {
                level: "high".to_owned(),
            },
            "setEffort",
        ),
        (ChatAction::Retry, "retry"),
        (
            ChatAction::Unqueue {
                entry: "q1".to_owned(),
                is_back_to_box: false,
            },
            "unqueueDrop",
        ),
        (skip, "skipQuestions"),
        (
            ChatAction::Answer {
                card: "c".to_owned(),
                answer: CardAnswer::SubSession { is_started: false },
            },
            "subSession",
        ),
    ];
    for (action, word) in cases {
        assert_eq!(
            check_given(&Granted::none(), &action),
            Err(unsupported(word)),
            "{word}"
        );
        assert_eq!(check_given(&all_given(), &action), Ok(()), "{word}");
    }
    for action in [
        send("go on"),
        ChatAction::Stop,
        ChatAction::Unqueue {
            entry: "q1".to_owned(),
            is_back_to_box: true,
        },
    ] {
        assert_eq!(check_given(&Granted::none(), &action), Ok(()));
    }
}

#[test]
fn what_a_phone_does_is_recorded_by_its_own_code() {
    assert_eq!(
        Action::of_command(&send("/compact")).map(Action::code),
        Some("slashCommand")
    );
    assert_eq!(
        Action::of_command(&ChatAction::Retry).map(Action::code),
        Some("send")
    );
    assert_eq!(
        Action::of_command(&ChatAction::SetEffort {
            level: "high".to_owned()
        })
        .map(Action::code),
        Some("setEffort")
    );
    for (action, code) in [
        (Action::Setting, "setting"),
        (Action::StopTask, "stopTask"),
        (Action::Branch, "branch"),
        (Action::EndChat, "endChat"),
        (Action::Worktree, "worktree"),
    ] {
        assert_eq!(action.code(), code);
    }
}
