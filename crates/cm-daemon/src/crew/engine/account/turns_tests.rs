use cm_proto::chat::{CardState, Question as Asked, QuestionOption};
use pretty_assertions::assert_eq;

use super::*;

fn row(id: &str, body: ItemBody) -> ChatItem {
    ChatItem {
        id: id.into(),
        order: 1,
        at: Timestamp::UNIX_EPOCH,
        fallback: None,
        body,
    }
}

fn added(id: &str, body: ItemBody) -> ChatEventBody {
    ChatEventBody::ItemAdded {
        item: row(id, body),
    }
}

/// As a conversation with Codex tells its past, once it is taken up again.
fn told(id: &str, body: ItemBody) -> ChatEventBody {
    ChatEventBody::ItemChanged {
        item: row(id, body),
    }
}

fn card(ask: CardAsk) -> ItemBody {
    ItemBody::Card(Box::new(Card {
        ask,
        state: CardState::Pending,
        words: Vec::new(),
    }))
}

fn asks(texts: &[&str], is_in_passing: bool) -> ItemBody {
    let option = |label: &str| QuestionOption {
        label: label.into(),
        description: None,
    };
    let questions = texts.iter().map(|text| Asked {
        text: (*text).into(),
        header: None,
        options: vec![option("Yes"), option("No")],
        is_multi: false,
        is_secret: false,
    });
    card(CardAsk::Question {
        questions: questions.collect(),
        is_in_passing,
    })
}

fn says(text: &str) -> ItemBody {
    ItemBody::Assistant {
        text: text.into(),
        text_total: None,
        is_streaming: false,
    }
}

fn ends(reason: TurnEndReason) -> ItemBody {
    ItemBody::TurnEnd {
        reason,
        files: Vec::new(),
        duration_ms: None,
        tokens: None,
        cost_usd: None,
    }
}

#[test]
fn a_codexs_question_is_the_persons_and_a_claudes_whoevers_answers_it() {
    let mut codex = Turns::new(Provider::Codex);
    let waits = |text: &str| Happened::Waits {
        card: "c1".into(),
        kind: CrewQuestionKind::Question,
        text: text.into(),
    };
    assert_eq!(
        codex.event(&added("c1", asks(&["Which port? "], false))),
        waits("Which port?")
    );
    assert_eq!(
        codex.event(&added(
            "c1",
            asks(&["Which port?", "", "Which host?"], false)
        )),
        waits("Which port?\nWhich host?")
    );
    let mut claude = Turns::new(Provider::Claude);
    assert_eq!(
        claude.event(&added("c1", asks(&["Which port?"], false))),
        Happened::Asked(Question {
            card: "c1".into(),
            count: 1,
            text: "Which port?".into(),
            options: vec!["Yes".into(), "No".into()],
        })
    );
}

#[test]
fn nobody_waits_for_a_question_asked_in_passing() {
    let mut codex = Turns::new(Provider::Codex);
    assert_eq!(
        codex.event(&added("c1", asks(&["Shall I tidy up too?"], true))),
        Happened::Answered("c1".into())
    );
}

#[test]
fn an_approval_names_the_program_that_asks() {
    for (provider, name) in [
        (Provider::Claude, "Claude Code"),
        (Provider::Codex, "Codex"),
    ] {
        let ask = CardAsk::Permission {
            tool: "Bash".into(),
            subject: "npm run docs".into(),
            description: None,
            options: Vec::new(),
            detail: None,
            detail_total: None,
        };
        assert_eq!(
            Turns::new(provider).event(&added("c1", card(ask))),
            Happened::Waits {
                card: "c1".into(),
                kind: CrewQuestionKind::Permission,
                text: format!(
                    "{name} asks whether Bash may run: npm run docs. Answer it in the conversation."
                ),
            }
        );
    }
}

#[test]
fn the_pasts_words_are_not_the_next_turns() {
    let mut codex = Turns::new(Provider::Codex);
    codex.event(&told("a1", says("All done, long ago.")));
    codex.event(&told("t1", ends(TurnEndReason::Done)));
    let ended = codex.event(&added("t2", ends(TurnEndReason::Done)));
    assert_eq!(ended, Happened::TurnEnded(TurnEnded::Done(String::new())));
    codex.event(&added("a2", says("Done now.")));
    let ended = codex.event(&added("t3", ends(TurnEndReason::Done)));
    assert_eq!(
        ended,
        Happened::TurnEnded(TurnEnded::Done("Done now.".into()))
    );
}

#[test]
fn a_failed_turn_says_which_limit_is_used_up_and_until_when() {
    let mut codex = Turns::new(Provider::Codex);
    let words = "You\u{2019}ve hit your usage limit.";
    let params = [
        (notice::DETAIL, words),
        (notice::KIND, notice::USAGE_LIMIT),
        (notice::WINDOW, "five_hour"),
        (notice::RESETS_AT, "2026-12-05T10:00:00Z"),
    ];
    let failed = ItemBody::Notice {
        code: notice::TURN_ERROR.into(),
        params: params
            .map(|(key, value)| (key.to_owned(), value.to_owned()))
            .into(),
    };
    codex.event(&added("n1", failed));
    let ended = codex.event(&added("t1", ends(TurnEndReason::Error)));
    let limit = Some(UsedUp {
        until: Some("2026-12-05T10:00:00Z".parse().unwrap()),
        window: Some(TeamQuotaWindow::FiveHour),
    });
    assert_eq!(
        ended,
        Happened::TurnEnded(TurnEnded::Failed(Failure {
            words: words.into(),
            limit,
        }))
    );
    // The next one's is its own.
    let ended = codex.event(&added("t2", ends(TurnEndReason::Error)));
    let Happened::TurnEnded(TurnEnded::Failed(failure)) = ended else {
        panic!("{ended:?}");
    };
    assert_eq!(failure, Failure::default());
}
