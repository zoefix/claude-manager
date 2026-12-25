use pretty_assertions::assert_eq;
use serde_json::json;

use super::*;

const ROW: &str = "q1@t1";
const COLOUR: &str = "Which colour should the page have?";
const NAME: &str = "What is it called?";
/// How the official server says both.
const BOTH: &str = "Which colour should the page have?\n- Blue\n- Red\n\nWhat is it called?";
/// Red it is, and in the person's own words its name.
const REPLY: &str = concat!(
    "<send_user_message_question_reply>[",
    r#"{"questionItemId":"q1","question":"Which colour should the page have?","answer":"Red"},"#,
    r#"{"questionItemId":"q1","question":"What is it called?","answer":"Ada \"the page\""}"#,
    "]</send_user_message_question_reply>",
);

fn asking(text: &str, questions: &Value) -> Value {
    json!({
        "type": "agentMessage",
        "id": "q1",
        "text": text,
        "phase": "final_answer",
        "delivery": "async",
        "questions": questions,
    })
}

fn asks_both() -> Value {
    let colour = json!({ "title": COLOUR, "options": ["Blue", "Red"] });
    let name = json!({ "title": NAME, "options": null });
    asking(BOTH, &json!([colour, name]))
}

fn both(standing: Standing) -> Asked {
    Asked {
        standing,
        ..Asked::of(&asks_both(), "t1").expect("two questions")
    }
}

/// One with both questions, as `standing`.
fn with(standing: Standing) -> Questions {
    Questions(vec![both(standing)])
}

fn a_message(words: &str) -> Value {
    json!({
        "type": "userMessage",
        "id": "u1",
        "content": [{ "type": "text", "text": words }],
    })
}

fn one_reply(question: &str, answer: &str) -> String {
    let reply = json!([{ "questionItemId": "q1", "question": question, "answer": answer }]);
    format!("{HEAD}{reply}{TAIL}")
}

fn picks(label: &str) -> QuestionAnswer {
    QuestionAnswer {
        labels: vec![label.to_owned()],
        other: None,
    }
}

fn writes(own: &str) -> QuestionAnswer {
    QuestionAnswer {
        labels: Vec::new(),
        other: Some(own.to_owned()),
    }
}

fn red_ada() -> Vec<QuestionAnswer> {
    vec![picks("Red"), writes("Ada \"the page\"")]
}

fn now() -> Timestamp {
    Timestamp::from_millisecond(1_798_021_717_000).expect("a time")
}

fn answered_by(by: ViewerKind, answers: Vec<QuestionAnswer>) -> CardState {
    CardState::Answered {
        answer: CardAnswer::Question {
            answers,
            is_skipped: false,
        },
        by,
        at: now(),
        viewer: None,
        label: None,
    }
}

fn card(state: CardState) -> ItemBody {
    let question = |text: &str, labels: &[&str]| Question {
        text: text.to_owned(),
        header: None,
        options: labels
            .iter()
            .map(|label| QuestionOption {
                label: (*label).to_owned(),
                description: None,
            })
            .collect(),
        is_multi: false,
        is_secret: false,
    };
    ItemBody::Card(Box::new(Card {
        ask: CardAsk::Question {
            questions: vec![question(COLOUR, &["Blue", "Red"]), question(NAME, &[])],
            is_in_passing: true,
        },
        state,
        words: Vec::new(),
    }))
}

fn words() -> ItemBody {
    ItemBody::Assistant {
        text: BOTH.to_owned(),
        text_total: None,
        is_streaming: false,
    }
}

fn row(body: ItemBody) -> Changed {
    vec![(ROW.to_owned(), body)]
}

fn rows(changed: Changed) -> Vec<String> {
    changed.into_iter().map(|(row, _)| row).collect()
}

#[test]
fn a_message_that_only_asks_is_a_card() {
    let mut questions = Questions::default();
    let asked = Asked::of(&asks_both(), "t1").expect("two questions");
    assert_eq!(questions.ask(asked.clone()), row(card(CardState::Pending)));
    assert!(questions.is_open(ROW) && !questions.is_open("q1@t2"));
    // Told again it is nothing new.
    assert_eq!(questions.ask(asked), Changed::new());

    for (text, options) in [
        ("Go on?", json!(null)),
        ("Go on?", json!([])),
        ("Go on?\n- Yes", json!(["Yes"])),
        (
            "Go on?\n- 1\n- 2\n- 3\n- 4\n- 5",
            json!(["1", "2", "3", "4", "5"]),
        ),
    ] {
        let item = asking(text, &json!([{ "title": "Go on?", "options": options }]));
        assert!(Asked::of(&item, "t1").is_some(), "{item}");
    }
}

#[test]
fn what_a_card_could_not_say_or_take_an_answer_to_stays_words() {
    let one = |text: &str, options: Value| {
        let question = json!({ "title": "Go on?", "options": options });
        asking(text, &json!([question]))
    };
    let several = |titles: &[&str]| {
        let questions = titles.iter().map(|title| json!({ "title": title }));
        asking(&titles.join("\n\n"), &Value::from_iter(questions))
    };
    let long = "x".repeat(MAX_TOOL_STRING_BYTES + 1);
    let mut cut = asks_both();
    cut["_cut"] = json!([{ "at": "/text", "total": 3_000_000 }]);
    let mut plan = asks_both();
    plan["type"] = json!("plan");
    for item in [
        cut,
        plan,
        several(&[]),
        several(&["1?", "2?", "3?", "4?", "5?"]),
        several(&["Go on?", "Go on?"]),
        several(&[" "]),
        several(&[long.as_str()]),
        // It says more than it asks.
        one("I wonder. Go on?\n- Yes", json!(["Yes"])),
        one("Go on?\n- Yes\n- Yes", json!(["Yes", "Yes"])),
        one("Go on?\n- Yes\nplease", json!(["Yes\nplease"])),
        one("Go on?\n- ", json!([""])),
        one("Go on?\n- 1", json!([1])),
    ] {
        assert_eq!(Asked::of(&item, "t1"), None, "{item}");
    }
    assert!(Asked::of(&several(&["1?", "2?", "3?", "4?"]), "t1").is_some());
}

#[test]
fn an_answer_goes_in_the_official_apps_own_form() {
    let questions = with(Standing::Open);
    let answers = [picks("Red"), writes("  Ada \"the page\"\n")];
    assert_eq!(questions.reply_to(ROW, &answers).as_deref(), Some(REPLY));
    let darker = QuestionAnswer {
        other: Some("but darker".to_owned()),
        ..picks("Red")
    };
    let reply = questions.reply_to(ROW, &[darker, writes("Ada")]);
    let reply = reply.expect("a message");
    assert!(reply.contains(r#""answer":"Red\nbut darker""#), "{reply}");
}

#[test]
fn an_answer_that_does_not_fit_is_no_message() {
    let two = QuestionAnswer {
        labels: vec!["Blue".to_owned(), "Red".to_owned()],
        other: None,
    };
    for answers in [
        vec![],
        vec![picks("Red")],
        vec![picks("Green"), writes("Ada")],
        vec![two, writes("Ada")],
        vec![picks("Red"), picks("Ada")],
        vec![picks("Red"), writes(" ")],
    ] {
        let reply = with(Standing::Open).reply_to(ROW, &answers);
        assert_eq!(reply, None, "{answers:?}");
    }
    // Nor to what nobody asks any more.
    assert_eq!(with(Standing::Open).reply_to("q2@t1", &red_ada()), None);
    assert_eq!(with(Standing::Passed).reply_to(ROW, &red_ada()), None);
}

#[test]
fn an_answer_is_shown_as_what_was_said() {
    let said = format!("{COLOUR}\nRed\n\n{NAME}\nAda \"the page\"");
    assert_eq!(shown(REPLY), said);
    assert_eq!(shown(&one_reply("Go on?", "Yes")), "Yes");
    assert!(is_reply(REPLY) && is_reply(&format!("\n{REPLY} ")));
    for words in [
        "Red",
        "",
        HEAD,
        &one_reply("Go on?", " "),
        &format!("{HEAD}[]{TAIL}"),
        &format!("{HEAD}Red{TAIL}"),
        &format!("And: {REPLY}"),
    ] {
        assert_eq!(shown(words), words);
        assert!(!is_reply(words), "{words}");
    }
}

#[test]
fn an_answer_reads_back_as_it_was_given() {
    let darker = QuestionAnswer {
        other: Some("but darker".to_owned()),
        ..picks("Red")
    };
    for colour in [picks("Blue"), darker, writes("Reddish"), writes("Red, no?")] {
        let given = vec![colour, writes("Ada\nor Eve")];
        let mut questions = with(Standing::Open);
        let reply = questions.reply_to(ROW, &given).expect("a message");
        let then = card(answered_by(ViewerKind::Unknown, given));
        assert_eq!(questions.answer(&reply, now()), row(then));
        assert_eq!(questions.answer(&reply, now()), Changed::new());
    }
}

/// Another app may leave one out, or write a question in its own way.
#[test]
fn an_answer_that_is_not_quite_as_ours_is_one_all_the_same() {
    let nothing = QuestionAnswer {
        labels: Vec::new(),
        other: None,
    };
    let reply = |entries: Value| format!("{HEAD}{entries}{TAIL}");
    let entry = |question: &str, answer: &str| json!({ "questionItemId": "q1", "question": question, "answer": answer });
    let ada = entry(NAME, "Ada");
    for (entries, answers) in [
        (json!([ada]), vec![nothing, writes("Ada")]),
        (
            json!([ada, entry(COLOUR, "Red")]),
            vec![picks("Red"), writes("Ada")],
        ),
        (
            json!([entry("Colour", "Red"), entry("Name", "Ada")]),
            vec![picks("Red"), writes("Ada")],
        ),
    ] {
        let then = card(answered_by(ViewerKind::Unknown, answers));
        let changed = with(Standing::Open).answer(&reply(entries), now());
        assert_eq!(changed, row(then));
    }
}

#[test]
fn whatever_else_the_person_says_leaves_the_questions_as_they_were_said() {
    let mut picture = a_message(REPLY);
    let image = json!({ "type": "localImage", "path": "/images/a.png" });
    picture["content"]
        .as_array_mut()
        .expect("parts")
        .push(image);
    for message in [a_message("Make it red"), a_message(""), picture] {
        let mut questions = with(Standing::Open);
        // The app passed this one on: it is not the person's.
        let report = a_message("[Sub-session update]\n\nIt is done.");
        assert_eq!(questions.hear(&report, now(), None), Changed::new());
        assert!(questions.is_open(ROW));

        assert_eq!(questions.hear(&message, now(), None), row(words()));
        assert!(!questions.is_open(ROW));
        assert_eq!(questions.hear(&message, now(), None), Changed::new());
        // Another app may still have its card there.
        let then = card(answered_by(ViewerKind::Unknown, red_ada()));
        assert_eq!(questions.hear(&a_message(REPLY), now(), None), row(then));
        assert_eq!(questions.hear(&message, now(), None), Changed::new());
    }
}

/// Only what the person wrote once the questions were there goes past them.
#[test]
fn what_was_written_by_then_goes_past_nothing() {
    let message = a_message("Then test it");
    for (keys, is_past) in [
        (vec![], false),
        (vec!["k1"], false),
        (vec!["k2", "k1"], false),
        (vec!["k1", "k3"], true),
        (vec!["k3"], true),
    ] {
        let known = ["k1", "k2"].map(str::to_owned).into_iter();
        let mut questions = Questions::default();
        questions.ask(both(Standing::Open).after(known));
        // Read again, as after a lost connection, they say nothing of it.
        assert_eq!(
            questions.read_again(vec![both(Standing::Open)]),
            Changed::new()
        );
        let keys: Vec<String> = keys.into_iter().map(str::to_owned).collect();
        let changed = questions.hear(&message, now(), Some(&keys));
        let expected = if is_past {
            row(words())
        } else {
            Changed::new()
        };
        assert_eq!(changed, expected, "{keys:?}");
        assert_eq!(questions.is_open(ROW), !is_past);
    }
}

#[test]
fn an_answer_is_to_the_newest_that_asks_so() {
    let mut questions = Questions::default();
    for (turn, title) in [("t1", "Go on?"), ("t2", "Go on?"), ("t3", "Which?")] {
        let item = asking(title, &json!([{ "title": title, "options": null }]));
        questions.ask(Asked::of(&item, turn).expect("a question"));
    }
    let mut answer = |question: &str| rows(questions.answer(&one_reply(question, "Yes"), now()));
    assert_eq!(answer("Go on?"), ["q1@t2"]);
    assert_eq!(answer("Go where?"), ["q1@t3"]);
    let other = REPLY.replace("q1", "q2");
    assert_eq!(questions.answer(&other, now()), Changed::new());
}

#[test]
fn an_answer_that_goes_nowhere_is_waited_for_again() {
    let state = answered_by(ViewerKind::Desktop, red_ada());
    let mut questions = with(Standing::Answered(Box::new(state)));
    assert_eq!(questions.take_back("Make it red"), Changed::new());
    let asked_again = row(card(CardState::Pending));
    assert_eq!(questions.take_back(REPLY), asked_again);
    assert_eq!(questions.take_back(REPLY), Changed::new());
}

#[test]
fn the_history_tells_how_questions_stand_but_for_what_only_is_known_here() {
    let answered = |by| Standing::Answered(Box::new(answered_by(by, red_ada())));
    let (here, there) = (answered(ViewerKind::Desktop), answered(ViewerKind::Unknown));
    let (open, passed) = (Standing::Open, Standing::Passed);
    for (known, read, then) in [
        (None, &open, &open),
        (None, &passed, &passed),
        (None, &there, &there),
        (Some(&open), &open, &open),
        (Some(&open), &passed, &passed),
        (Some(&open), &there, &there),
        (Some(&passed), &open, &passed),
        (Some(&passed), &there, &there),
        (Some(&here), &open, &here),
        (Some(&here), &passed, &here),
        (Some(&here), &there, &here),
    ] {
        let mut questions = known.map_or_else(Questions::default, |known| with(known.clone()));
        let changed = questions.read_again(vec![both(read.clone())]);
        let is_new = known != Some(then);
        let expected = if is_new {
            row(both(then.clone()).body())
        } else {
            Changed::new()
        };
        assert_eq!(changed, expected, "{known:?}, and read {read:?}");
        assert_eq!(questions.0, [both(then.clone())]);
    }
}

#[test]
fn what_the_history_does_not_reach_is_asked_no_more() {
    let state = answered_by(ViewerKind::Desktop, red_ada());
    let mut answered = both(Standing::Answered(Box::new(state)));
    answered.row = "q1@t0".to_owned();
    let mut questions = Questions(vec![answered.clone(), both(Standing::Open)]);
    assert_eq!(questions.read_again(Vec::new()), row(words()));
    assert_eq!(questions.0, [answered, both(Standing::Passed)]);
}

#[test]
fn only_the_newest_can_still_be_answered() {
    let mut questions = Questions::default();
    for n in 0..=MAX_KEPT {
        let asked = Asked::of(&asks_both(), &format!("t{n}"));
        questions.ask(asked.expect("two questions"));
    }
    assert_eq!(rows(questions.let_go()), ["q1@t0"]);
    assert_eq!(questions.let_go(), Changed::new());
    assert!(questions.is_open("q1@t1") && !questions.is_open("q1@t0"));
}
