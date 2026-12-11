//! Each notice as the app reads it back (`newsLines.json`: `posts`, and 駕駛員's `board_line_…`
//! entries): a change of words here is one there too.

use cm_proto::CrewVerdict;
use pretty_assertions::assert_eq;
use serde_json::Value;

use super::words::{self, Comment, task};

const LINES: &str = include_str!("../../../../cm-crew-news/newsLines.json");

fn sample(list: &str, name: &str) -> String {
    let lines: Value = serde_json::from_str(LINES).expect("JSON");
    let found = lines[list]
        .as_array()
        .and_then(|samples| samples.iter().find(|sample| sample["name"] == name));
    let text = found.and_then(|sample| sample["text"].as_str());
    text.unwrap_or_else(|| panic!("no {name} in {list}"))
        .to_owned()
}

fn list(paths: &[&str]) -> Vec<String> {
    paths.iter().map(|path| (*path).to_owned()).collect()
}

fn limits() -> String {
    task("t00006", "登入失敗次數限制")
}

fn form() -> String {
    task("t00002", "登入頁表單樣式")
}

fn session() -> String {
    task("t00003", "登入狀態與權杖更新")
}

#[test]
fn members_read_the_posts_as_the_app_does() {
    let posts = [
        (
            "post_merged",
            words::merged(
                &limits(),
                "cm/goal/o1role",
                &list(&["src/auth/limits.rs", "src/auth/mod.rs"]),
            ),
        ),
        ("post_goal_merged", words::goal_merged(&limits())),
        (
            "post_landed",
            words::landed(
                "桌面版捲動卡頓",
                "main",
                &list(&[
                    "apps/desktop/src/ui/Button.tsx",
                    "apps/desktop/src/ui/List.tsx",
                ]),
            ),
        ),
        (
            "post_overlap",
            words::overlap(
                (
                    &form(),
                    "t00002",
                    &list(&["apps/desktop/src/features/auth/"]),
                ),
                (&session(), "t00003", &[]),
                &list(&["apps/desktop/src/features/auth/"]),
            ),
        ),
        ("post_handoff", words::handoff(&limits())),
    ];
    for (name, said) in posts {
        assert_eq!(said, sample("posts", name), "{name}");
    }
}

#[test]
fn a_review_s_rounds_read_as_the_app_does() {
    let aria = Comment {
        file: "apps/desktop/src/features/auth/SignIn.tsx",
        line: Some(42),
        text: "錯誤訊息沒有 aria-live。",
    };
    let contrast = Comment {
        file: "apps/desktop/src/features/auth/SignIn.module.css",
        line: None,
        text: "深色模式對比不足。",
    };
    let focus = Comment {
        file: "apps/desktop/src/features/auth/SignIn.tsx",
        line: None,
        text: "按鈕少了 focus 樣式。",
    };
    let rounds = [
        (
            "review_verdict",
            words::verdict(
                &form(),
                "t00014",
                "審查",
                1,
                Some(CrewVerdict::FixThenMerge),
            ),
        ),
        (
            "review_no_verdict",
            words::verdict(&form(), "t00014", "審查", 2, None),
        ),
        (
            "review_sent_back",
            words::sent_back(&form(), "t00014", "審查", 1, &[aria, contrast]),
        ),
        (
            "review_sent_back_one",
            words::sent_back(&form(), "t00014", "審查", 2, &[focus]),
        ),
        (
            "review_note",
            words::sent_back(&form(), "t00014", "審查", 2, &[]),
        ),
        (
            "review_fixed",
            words::fix_back(&form(), "t00014", "審查", 2),
        ),
        (
            "review_rounds_over",
            words::rounds_used(&form(), "t00014", "審查"),
        ),
    ];
    for (name, said) in rounds {
        assert_eq!(said, sample("posts", name), "{name}");
    }
}

#[test]
fn the_pilot_reads_its_lines_as_the_app_does() {
    let readers = [
        (session(), list(&["src/auth/limits.rs"])),
        (
            task("t00007", "登入流程測試"),
            list(&["tests/auth/limits.rs"]),
        ),
    ];
    let lines = [
        (
            "board_line_merged",
            words::lead_merged(&limits(), &words::readers(&readers)),
        ),
        (
            "board_line_landed",
            words::lead_landed(
                "桌面版捲動卡頓",
                "main",
                &words::readers(&[(form(), list(&["apps/desktop/src/ui/Button.tsx"]))]),
            ),
        ),
        (
            "board_line_overlap",
            words::lead_overlap(
                &form(),
                &session(),
                &list(&["apps/desktop/src/features/auth/", "src/auth/session.ts"]),
            ),
        ),
    ];
    for (name, said) in lines {
        assert_eq!(format!("Board: {said}"), sample("entries", name), "{name}");
    }
}
