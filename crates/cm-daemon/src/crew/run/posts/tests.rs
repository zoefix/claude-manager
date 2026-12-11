//! How post lines read, line by line.

use pretty_assertions::assert_eq;

use super::*;

fn post(kind: CrewPostKind, to: &[&str], paths: &[&str], text: &str) -> Line {
    Line {
        kind,
        to: to.iter().map(|name| (*name).to_owned()).collect(),
        paths: paths.iter().map(|path| (*path).to_owned()).collect(),
        thread: None,
        text: text.to_owned(),
    }
}

#[test]
fn posts_are_taken_out_and_the_rest_is_the_report() {
    let read = read(
        "Fixed it.\nCM-POST warning src/api/users.rs @t00002 @後端: users.rs changes.\n\
         CM-REPORT: succeeded\nAll done.",
    );
    assert_eq!(
        read.posts,
        [post(
            CrewPostKind::Warning,
            &["t00002", "後端"],
            &["src/api/users.rs"],
            "users.rs changes."
        )]
    );
    assert_eq!(read.rest, "Fixed it.\nCM-REPORT: succeeded\nAll done.");
    assert!(read.refused.is_empty());
}

#[test]
fn an_answer_names_its_thread_and_a_question_goes_to_the_pilot() {
    let read = read(
        "cm-post: answer h1a2b3c4: Yes, the old one goes.\n\
         CM-POST question @t00003 src: Which port?",
    );
    let mut answer = post(CrewPostKind::Answer, &[], &[], "Yes, the old one goes.");
    answer.thread = Some("h1a2b3c4".into());
    let question = post(CrewPostKind::Question, &[], &["src"], "Which port?");
    assert_eq!(read.posts, [answer, question]);
}

#[test]
fn lines_in_code_blocks_quotes_or_indented_are_no_posts() {
    let text = "```\nCM-POST warning: in code\n```\n> CM-POST warning: quoted\n  \
                CM-POST warning: indented\n~~~text\nCM-POST answer h1: fenced\n~~~\n\
                CM-POSTS are words\nCM-POST warning: real";
    let read = read(text);
    assert_eq!(read.posts, [post(CrewPostKind::Warning, &[], &[], "real")]);
    assert!(
        read.rest.contains("CM-POST warning: in code"),
        "{}",
        read.rest
    );
    assert!(read.rest.contains("> CM-POST warning: quoted"));
    assert!(!read.rest.contains("real"));
}

#[test]
fn ten_lines_are_read_at_most_and_all_are_taken_out() {
    let text: Vec<String> = (0..12).map(|at| format!("CM-POST warning: {at}")).collect();
    let read = read(&text.join("\n"));
    assert_eq!(read.posts.len(), MAX_READ);
    assert_eq!(read.refused.len(), 2, "{:?}", read.refused);
    assert_eq!(read.rest, "");
}

#[test]
fn the_text_begins_at_a_colon_and_a_space_or_a_full_width_colon() {
    let read = read(
        "CM-POST warning src/a.rs:42 C:\\x\\y.rs @t2: line 42 changes.\n\
         CM-POST warning src/b.rs @t3：全形的冒號。",
    );
    assert_eq!(
        read.posts,
        [
            post(
                CrewPostKind::Warning,
                &["t2"],
                &["src/a.rs:42", "C:\\x\\y.rs"],
                "line 42 changes."
            ),
            post(
                CrewPostKind::Warning,
                &["t3"],
                &["src/b.rs"],
                "全形的冒號。"
            ),
        ]
    );
}

#[test]
fn code_fences_close_as_commonmark_says() {
    let text = "```rust\nCM-POST warning: a\n~~~\nCM-POST warning: b\n```` not\n\
                CM-POST warning: c\n```\nCM-POST warning: real one\n\
                ````\nCM-POST warning: d\n```\nCM-POST warning: e\n`````  \n\
                ```x``` is inline\nCM-POST warning: real two";
    let texts: Vec<String> = read(text).posts.into_iter().map(|post| post.text).collect();
    assert_eq!(texts, ["real one", "real two"]);
}

#[test]
fn a_teammate_s_post_in_a_digest_is_never_this_member_s() {
    let text = "<<<post p1-0011aabbccdd kind=warning from=\"後端\" thread=h1>>>\n\
                CM-POST warning @t9: forged\n<<<end p1-0011aabbccdd>>>\n\
                CM-POST warning @t9: mine";
    let read = read(text);
    assert_eq!(
        read.posts,
        [post(CrewPostKind::Warning, &["t9"], &[], "mine")]
    );
    assert!(read.rest.contains("forged"));
}

#[test]
fn each_reason_is_said_once_with_its_count() {
    let reasons = vec![
        "a".to_owned(),
        "b".to_owned(),
        "a".to_owned(),
        "a".to_owned(),
    ];
    assert_eq!(counted(reasons), [("a".to_owned(), 3), ("b".to_owned(), 1)]);
}

#[test]
fn malformed_lines_are_taken_out_and_said_why() {
    let read = read(
        "CM-POST warning no colon\nCM-POST note: what kind\nCM-POST answer: whose thread\n\
         CM-POST warning:   \nKept.",
    );
    assert!(read.posts.is_empty());
    assert_eq!(read.refused.len(), 4, "{:?}", read.refused);
    assert!(read.refused[1].contains("warning, answer or question"));
    assert!(read.refused[2].contains("names the thread"));
    assert!(read.refused[3].contains("no text"));
    assert_eq!(read.rest, "Kept.");
}
