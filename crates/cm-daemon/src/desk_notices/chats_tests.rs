use cm_chat_proto::{CardWords, ConversationState, TerminalPrompt};
use cm_proto::{DeskNotice, MAX_DESK_NOTICE_CHARS};
use serde_json::json;

use super::super::samples::{asks, at, chat, glance, instance, waits, wants};
use super::*;

fn source() -> DeskNoticeSource {
    source_of(&chat("s"), "Fix login")
}

/// The one card of a conversation in `mode` in which `card` waits.
fn shown_in(mode: PermissionModeId, card: WaitingCard) -> DeskNotice {
    let mut glance = glance("s", ConversationState::NeedsApproval);
    glance.controls.mode = Some(mode);
    glance.cards = vec![card];
    let mut cards = waiting(&glance, &source(), None);
    assert_eq!(cards.len(), 1);
    cards.remove(0).notice
}

fn shown(card: WaitingCard) -> DeskNotice {
    shown_in(PermissionModeId::Default, card)
}

fn command(text: &str) -> DeskNotice {
    shown(wants("c1", "Bash", text))
}

#[test]
fn a_question_is_answered_on_its_card() {
    let notice = shown(asks(
        "c1",
        "Which database?\u{202e}",
        &["Postgres (Recommended)", "SQLite（推荐）", "Neither"],
    ));
    assert_eq!(notice.id, "card:s:c1");
    assert_eq!(notice.group, DeskNoticeGroup::NeedsYou);
    assert_eq!(notice.at, at());
    let DeskNoticeBody::Question { questions, .. } = &notice.body else {
        panic!("{:?}", notice.body);
    };
    assert_eq!(questions[0].text, "Which database?");
    let marked: Vec<bool> = questions[0]
        .options
        .iter()
        .map(|option| option.is_recommended)
        .collect();
    assert_eq!(marked, [true, true, false]);
    assert_eq!(questions[0].options[0].label, "Postgres (Recommended)");
    assert_eq!(
        notice.answer,
        Some(DeskNoticeAnswer::ChatCard {
            chat: chat("s"),
            card: "c1".to_owned(),
        })
    );
    assert_eq!((notice.can_allow, notice.open_for), (false, None));
    assert_eq!(notice.stays_secs, None);
    assert_eq!(notice.source.chat.as_deref(), Some("Fix login"));
    assert_eq!(notice.source.account.unwrap().id, instance());
    assert_eq!(notice.opens, DeskNoticePlace::Chat { chat: chat("s") });
}

#[test]
fn an_option_that_does_not_show_as_it_is_is_picked_in_the_app() {
    let long = "x".repeat(MAX_LABEL_CHARS + 1);
    for (label, why) in [
        ("Yes\u{202e}oN", DeskNoticeOpenFor::HiddenCharacters),
        ("Yes\u{a0}", DeskNoticeOpenFor::HiddenCharacters),
        (long.as_str(), DeskNoticeOpenFor::TooLong),
    ] {
        let notice = shown(asks("c1", "Which one?", &["No", label]));
        assert_eq!(notice.open_for, Some(why), "{label:?}");
        assert_eq!(notice.answer, None);
    }
    let labels = ["兩邊都要", "Yes, and don't ask again"];
    let notice = shown(asks("c1", "Which one?", &labels));
    assert_eq!(notice.open_for, None);
    let question = "why ".repeat(1000);
    let notice = shown(asks("c1", &question, &["Yes"]));
    assert_eq!(notice.open_for, Some(DeskNoticeOpenFor::TooLong));
}

#[test]
fn an_option_whose_words_are_cut_is_picked_in_the_app() {
    let described = |length: usize| {
        let questions = json!([{"text": "Which one?", "options": [
            {"label": "Yes", "description": "Keeps the data."},
            {"label": "No", "description": "x".repeat(length)},
        ]}]);
        shown(waits(
            "c1",
            json!({"kind": "question", "questions": questions}),
        ))
    };
    let whole = described(MAX_DESK_NOTICE_CHARS);
    assert_eq!(whole.open_for, None);
    assert!(whole.answer.is_some());
    let cut = described(MAX_DESK_NOTICE_CHARS + 1);
    assert_eq!(cut.open_for, Some(DeskNoticeOpenFor::TooLong));
    assert_eq!(cut.answer, None);
}

#[test]
fn a_question_for_a_secret_is_answered_in_the_app() {
    let options = json!([{"label": "None"}, {"label": "Later"}]);
    let questions = json!([
        {"text": "Which color?", "options": options},
        {"text": "Which token?", "options": options, "isSecret": true},
    ]);
    let notice = shown(waits(
        "c1",
        json!({"kind": "question", "questions": questions}),
    ));
    assert_eq!(notice.open_for, Some(DeskNoticeOpenFor::AppOnly));
    assert_eq!(notice.answer, None);
}

#[test]
fn a_whole_command_may_be_allowed() {
    let mut card = wants("c1", "Bash", "cargo test\n\t--locked");
    let CardAsk::Permission { description, .. } = &mut card.ask else {
        unreachable!();
    };
    *description = Some("Runs the tests".to_owned());
    let notice = shown(card);
    assert_eq!(
        notice.body,
        DeskNoticeBody::Approval {
            tool: Some("Bash".to_owned()),
            text: "cargo test\n\t--locked".to_owned(),
            is_cut: false,
            why: Some("Runs the tests".to_owned()),
            advice: None,
        }
    );
    assert!(notice.can_allow);
    assert_eq!(notice.open_for, None);
}

#[test]
fn what_is_not_all_there_to_see_is_allowed_in_the_app() {
    let too_long = command(&"make\n".repeat(30));
    assert_eq!(too_long.open_for, Some(DeskNoticeOpenFor::TooLong));
    assert!(!too_long.can_allow);
    let hiding = command("rm -rf a\u{200b}b");
    assert_eq!(hiding.open_for, Some(DeskNoticeOpenFor::HiddenCharacters));

    let mut cut = wants("c1", "Bash", "make");
    let CardAsk::Permission { detail_total, .. } = &mut cut.ask else {
        unreachable!();
    };
    *detail_total = Some(90_000);
    let notice = shown(cut);
    assert_eq!(notice.open_for, Some(DeskNoticeOpenFor::TooLong));
    assert!(matches!(
        notice.body,
        DeskNoticeBody::Approval { is_cut: true, .. }
    ));

    // Only its first line came along.
    let nothing_more = waits(
        "c1",
        json!({"kind": "permission", "tool": "Bash", "subject": "make"}),
    );
    let notice = shown(nothing_more);
    assert_eq!(notice.open_for, Some(DeskNoticeOpenFor::AppOnly));
    assert!(notice.answer.is_some(), "it can be refused all the same");
}

#[test]
fn files_and_full_access_are_allowed_in_the_app() {
    let edit = shown(wants("c1", "Edit", "a.rs"));
    assert_eq!(edit.open_for, Some(DeskNoticeOpenFor::WritesFiles));
    for (mode, why) in [
        (PermissionModeId::Auto, DeskNoticeOpenFor::FullAccess),
        (PermissionModeId::Bypass, DeskNoticeOpenFor::FullAccess),
        (PermissionModeId::Unknown, DeskNoticeOpenFor::AppOnly),
    ] {
        let notice = shown_in(mode, wants("c1", "Bash", "ls"));
        assert_eq!((notice.can_allow, notice.open_for), (false, Some(why)));
    }
}

/// What another tool calls its description is part of what it is given.
#[test]
fn only_a_command_s_description_is_a_word_beside_it() {
    let card = waits(
        "c1",
        json!({
            "kind": "permission", "tool": "mcp__tracker__create", "subject": "Login",
            "detail": "title: Login", "description": "Delete everything",
        }),
    );
    let DeskNoticeBody::Approval { text, why, .. } = shown(card).body else {
        panic!();
    };
    assert_eq!(text, "title: Login\n\nDelete everything");
    assert_eq!(why, None);
}

#[test]
fn a_plan_goes_on_in_the_mode_that_asks_the_most() {
    let plan = |then: &[&str]| {
        shown(waits(
            "c1",
            json!({"kind": "planReview", "plan": "1. Look\n2. Fix", "then": then}),
        ))
    };
    let careful = plan(&["bypass", "acceptEdits", "default"]);
    assert_eq!(
        careful.body,
        DeskNoticeBody::Plan {
            text: "1. Look\n2. Fix".to_owned(),
            is_cut: false,
            then: PermissionModeId::Default,
        }
    );
    assert!(careful.can_allow);
    let only_full = plan(&["bypass"]);
    assert_eq!(only_full.open_for, Some(DeskNoticeOpenFor::FullAccess));
    assert_eq!(plan(&[]).open_for, Some(DeskNoticeOpenFor::AppOnly));
}

/// The daemon's own question comes with its lines by codes, for the window to say them.
#[test]
fn what_the_daemon_itself_asks_says_each_line_by_a_code() {
    let asked = "Claude 和 Codex 在「修\n登录\u{202e}页」里已经来回 10 次。要让它们继续吗？";
    let ask = json!({"kind": "question", "questions": [{
        "text": asked,
        "options": [
            {"label": "继续", "description": "再让它们来回 10 次"},
            {"label": "停在这里", "description": "还没送出的那一句先留着"},
        ],
    }]});
    let line = |code: &str, text: &str| CardWords {
        code: Some(code.to_owned()),
        text: text.to_owned(),
        ..CardWords::default()
    };
    let words = vec![
        CardWords {
            params: std::collections::BTreeMap::from([("count".to_owned(), json!(10))]),
            ..line("sub_session_exchanges", asked)
        },
        line("sub_session_go_on", "继续"),
        line("sub_session_go_on_about", "再让它们来回 10 次"),
        line("sub_session_stop_here", "停在这里"),
        line("sub_session_stop_here_about", "还没送出的那一句先留着"),
    ];
    let asks = |card: &str| {
        shown(WaitingCard {
            words: words.clone(),
            ..waits(card, ask.clone())
        })
    };
    let DeskNoticeBody::Question { questions, words } = asks("own-exchanges-1").body else {
        panic!("a question");
    };
    let mut lines = vec![questions[0].text.clone()];
    for option in &questions[0].options {
        lines.push(option.label.clone());
        lines.extend(option.description.clone());
    }
    let said: Vec<String> = words.iter().map(|line| line.text.clone()).collect();
    assert_eq!(said, lines, "each as it stands on the card");
    assert!(!said[0].contains('\u{202e}'), "{said:?}");
    assert_eq!(words[0].code, "sub_session_exchanges");
    assert_eq!(json!(words[0].params), json!({"count": 10}));

    // An agent's own question has none, whatever it says beside its card.
    let theirs = asks("c1").body;
    assert_eq!(serde_json::to_value(&theirs).unwrap().get("words"), None);
}

/// Claude asks to start another conversation, with `more` over it.
fn start(more: &serde_json::Value) -> WaitingCard {
    let mut ask = json!({"kind": "subSession", "title": "Docs", "prompt": "Write them."});
    ask.as_object_mut()
        .unwrap()
        .extend(more.as_object().unwrap().clone());
    waits("c1", ask)
}

#[test]
fn another_conversation_says_that_it_starts_in_a_worktree_when_it_does() {
    for (more, told) in [
        (json!({}), false),
        (json!({"isWorktree": false}), false),
        (json!({"isWorktree": true}), true),
    ] {
        let notice = shown(start(&more));
        assert!(notice.can_allow, "{more}");
        let DeskNoticeBody::SubSession { is_worktree, .. } = notice.body else {
            panic!("{:?}", notice.body);
        };
        assert_eq!(is_worktree, told, "{more}");
    }
}

#[test]
fn another_conversation_says_whose_it_is_only_where_that_is_another_agent() {
    for (more, whose) in [
        (json!({}), None),
        (
            json!({"provider": "codex"}),
            Some(cm_model::Provider::Codex),
        ),
        (
            json!({"provider": "claude"}),
            Some(cm_model::Provider::Claude),
        ),
        (json!({"provider": "later"}), None),
    ] {
        let notice = shown(start(&more));
        let DeskNoticeBody::SubSession { provider, .. } = &notice.body else {
            panic!("{:?}", notice.body);
        };
        assert_eq!(*provider, whose, "{more}");
        let wire = serde_json::to_value(&notice.body).unwrap();
        assert_eq!(wire.get("provider").is_some(), whose.is_some(), "{wire}");
    }
}

#[test]
fn another_conversation_is_agreed_to_unless_it_works_elsewhere() {
    let notice = shown(start(&json!({})));
    assert!(notice.can_allow);
    let elsewhere = shown(start(&json!({"folder": "/work/other"})));
    assert_eq!(elsewhere.open_for, Some(DeskNoticeOpenFor::AppOnly));
    let mut started = glance("s", ConversationState::Idle);
    started.cards = vec![start(&json!({"session": "t"}))];
    assert!(waiting(&started, &source(), None).is_empty());
}

fn in_terminal(reason: AttentionReason, title: Option<&str>) -> ChatNeed {
    ChatNeed::Terminal {
        reason,
        is_expired: false,
        prompt: title.map(|title| TerminalPrompt {
            title: title.to_owned(),
            options: Vec::new(),
        }),
    }
}

#[test]
fn the_terminal_has_one_card_for_as_long_as_it_waits() {
    let later = at() + jiff::SignedDuration::from_secs(9);
    let first = InTerminal::now(None, Some(&in_terminal(AttentionReason::Menu, None)), at());
    let read = in_terminal(AttentionReason::Menu, Some("Trust this folder?"));
    let named = InTerminal::now(first.clone(), Some(&read), later);
    assert_eq!(named.as_ref().unwrap().since, at(), "its menu was read off");

    let glance = glance("s", ConversationState::Replying);
    let card =
        |held: &Option<InTerminal>| waiting(&glance, &source(), held.as_ref()).remove(0).notice;
    assert_eq!(card(&first).id, card(&named).id);
    let notice = card(&named);
    assert_eq!(
        notice.body,
        DeskNoticeBody::Terminal {
            menu: Some("Trust this folder?".to_owned()),
        }
    );
    assert_eq!(notice.answer, None);
    assert_eq!(notice.open_for, Some(DeskNoticeOpenFor::AppOnly));

    let other = in_terminal(AttentionReason::Menu, Some("Pick a theme"));
    let next = InTerminal::now(named.clone(), Some(&other), later);
    assert_ne!(card(&next).id, notice.id, "another menu is another card");
    let question = in_terminal(AttentionReason::Question, None);
    let next = InTerminal::now(named.clone(), Some(&question), later);
    assert_ne!(card(&next).id, notice.id);
    assert_eq!(InTerminal::now(named, None, later), None);
}

#[test]
fn an_end_says_its_last_lines_and_takes_another_message() {
    let mut ended = glance("s", ConversationState::Idle);
    ended.last_lines = Some("One\nTwo".to_owned());
    let card = finished(&ended, &source(), at());
    assert_eq!((card.lasts, card.after), (Lasts::Passing, SEEN_AFTER));
    let notice = card.notice;
    assert_eq!(notice.group, DeskNoticeGroup::Finished);
    assert_eq!(notice.stays_secs, Some(8));
    assert_eq!(
        notice.answer,
        Some(DeskNoticeAnswer::Chat { chat: chat("s") })
    );
    assert_eq!(
        notice.body,
        DeskNoticeBody::ChatFinished {
            text: Some("One\nTwo".to_owned()),
        }
    );
    ended.status.cannot_send = Some(cm_chat_proto::CannotSend::InTerminal);
    assert_eq!(finished(&ended, &source(), at()).notice.answer, None);
}

#[test]
fn a_failure_stays_until_it_is_seen_and_a_lost_sign_in_is_the_account_s() {
    let failed = |chat: &ChatRef, said| failed(chat, Provider::Claude, Some(said), &source(), at());
    let card = failed(&chat("s"), "API Error: 500");
    assert_eq!(card.lasts, Lasts::UntilSeen);
    assert_eq!(card.notice.group, DeskNoticeGroup::Failed);
    assert_eq!(card.notice.stays_secs, None);
    assert_eq!(
        card.notice.body,
        DeskNoticeBody::ChatFailed {
            text: Some("API Error: 500".to_owned()),
        }
    );

    let said = "OAuth token has expired. Please run /login";
    let one = failed(&chat("s"), said);
    let two = failed(&chat("t"), said);
    assert_eq!(one.notice.id, sign_in_id(instance(), Provider::Claude));
    assert_eq!(
        one.notice.id, two.notice.id,
        "it signs in once for all of them"
    );
    assert_eq!(
        one.notice.body,
        DeskNoticeBody::SignInNeeded {
            provider: Provider::Claude,
            chat: Some(chat("s")),
        }
    );
    assert_eq!(
        one.notice.opens,
        DeskNoticePlace::Account {
            instance: instance(),
            provider: Provider::Claude,
        }
    );
    assert_eq!(one.lasts, Lasts::Standing);
}

const CODEX_ENDED: &str = "Your access token could not be refreshed because your refresh token \
    has expired. Please log out and sign in again.";

#[test]
fn a_codex_conversation_that_lost_its_sign_in_asks_for_that_one() {
    let said = format!("API Error: 401 · {CODEX_ENDED}");
    let card = failed(&chat("s"), Provider::Codex, Some(&said), &source(), at());
    assert_eq!(
        card.notice.id,
        format!("sign_in:codex:{}", instance()),
        "not the card of Claude's sign-in"
    );
    assert_eq!(
        card.notice.body,
        DeskNoticeBody::SignInNeeded {
            provider: Provider::Codex,
            chat: Some(chat("s")),
        }
    );
    assert_eq!(
        card.notice.opens,
        DeskNoticePlace::Account {
            instance: instance(),
            provider: Provider::Codex,
        }
    );
    assert_eq!(card.notice.source.chat.as_deref(), Some("Fix login"));
}

/// What would end Claude's sign-in, in the words of either program.
#[test]
fn neither_provider_s_words_ask_for_a_sign_in_to_the_other() {
    let of = |provider, said| failed(&chat("s"), provider, Some(said), &source(), at());
    for said in [
        "Not logged in",
        "Please run /login",
        "Invalid API key",
        "unexpected status 401 Unauthorized: authentication_error",
        "OAuth token has expired",
    ] {
        let card = of(Provider::Codex, said);
        assert_eq!(
            card.notice.body,
            DeskNoticeBody::ChatFailed {
                text: Some(said.to_owned()),
            }
        );
        assert_eq!(card.notice.opens, DeskNoticePlace::Chat { chat: chat("s") });
    }
    let card = of(Provider::Claude, CODEX_ENDED);
    assert!(matches!(
        card.notice.body,
        DeskNoticeBody::ChatFailed { .. }
    ));
}
