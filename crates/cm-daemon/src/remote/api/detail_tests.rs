use cm_chat_proto::{ImageType, ToolCategory, ToolState};
use serde_json::json;

use super::*;

fn call(name: &str) -> ToolCall {
    ToolCall {
        call: "toolu_1".to_owned(),
        name: name.to_owned(),
        category: ToolCategory::Other,
        group: "g".to_owned(),
        target: None,
        state: ToolState::Done,
        is_blocked: false,
        is_refused: false,
        file_change: None,
        input: Some(json!({ "command": "ls" })),
        output: Some("a.txt".to_owned()),
        output_total: None,
        detail: None,
        ended_at: None,
        crew: None,
    }
}

fn held(call: ToolCall) -> ChatItem {
    ChatItem {
        id: "x".to_owned(),
        order: 1,
        at: cm_chat_proto::Timestamp::UNIX_EPOCH,
        fallback: None,
        body: ItemBody::Tool(Box::new(call)),
    }
}

#[test]
fn neither_the_crews_calls_nor_a_request_to_approve_a_command_are_read_whole() {
    assert!(readable_call(held(call("Bash"))).is_some());
    for name in [
        ASK_CALL,
        "mcp__crew__merge",
        "mcp__plugin_cm-desktop_crew__start",
    ] {
        assert!(readable_call(held(call(name))).is_none(), "{name}");
    }
    let mut said = held(call("Bash"));
    said.body = ItemBody::Assistant {
        text: "hi".to_owned(),
        text_total: None,
        is_streaming: false,
    };
    assert!(readable_call(said).is_none());
}

#[test]
fn a_picture_goes_by_its_id_and_not_by_its_bytes() {
    let picture = ToolDetail::Image {
        media_type: ImageType::Png,
        data: Some("AAAA".to_owned()),
        bytes: Some(3),
    };
    let (detail, images) = without_pictures(Some(picture), "read");
    assert_eq!(images, ["tool:0:read"]);
    assert_eq!(
        detail,
        Some(ToolDetail::Image {
            media_type: ImageType::Png,
            data: None,
            bytes: Some(3),
        })
    );
    let let_go = ToolDetail::Image {
        media_type: ImageType::Png,
        data: None,
        bytes: Some(900_000),
    };
    assert!(without_pictures(Some(let_go), "read").1.is_empty());
}

#[test]
fn a_task_output_page_holds_at_most_a_page_on_character_boundaries() {
    let text = "輸".repeat(TASK_OUTPUT_PAGE_BYTES);
    let mut whole = String::new();
    let mut offset = 0;
    loop {
        let page = output_page(&text, offset, 7, true).unwrap();
        assert!(page.output.len() <= TASK_OUTPUT_PAGE_BYTES);
        assert!(fits(&page));
        assert_eq!((page.total, page.is_running), (7, true));
        whole.push_str(&page.output);
        match page.next {
            Some(next) => offset = next,
            None => break,
        }
    }
    assert_eq!(whole, text);
    assert_eq!(
        output_page(&text, 1, 7, false),
        Err(ApiError::Invalid {
            field: "offset".to_owned()
        }),
        "not on a character's boundary"
    );
    assert!(output_page("", 0, 0, false).unwrap().next.is_none());
    // Escapes that would make the page's JSON larger than an answer.
    let escaped = "\u{1}".repeat(TASK_OUTPUT_PAGE_BYTES);
    let page = output_page(&escaped, 0, 0, false).unwrap();
    assert!(fits(&page) && page.next.is_some());
}

#[test]
fn a_tool_detail_page_gives_up_its_typed_detail_before_its_output() {
    let mut page = ToolDetailPage {
        input: Some(json!({ "command": "ls" })),
        detail: Some(ToolDetail::Bash {
            stdout: "\u{1}".repeat(40_000),
            stderr: String::new(),
            is_interrupted: false,
            note: String::new(),
            cut_chars: 0,
        }),
        is_detail_cut: false,
        images: Vec::new(),
        output: "o".repeat(TOOL_DETAIL_PAGE_BYTES),
        output_total: 200_000,
        next: Some(65_536),
    };
    fit_detail(&mut page, 0);
    assert!(fits(&page));
    assert!(page.is_detail_cut && page.detail.is_none());
    assert_eq!(
        page.output.len(),
        TOOL_DETAIL_PAGE_BYTES,
        "the output stays whole"
    );
    let mut escaped = ToolDetailPage {
        output: "\u{1}".repeat(TOOL_DETAIL_PAGE_BYTES),
        detail: None,
        is_detail_cut: false,
        ..page
    };
    fit_detail(&mut escaped, 100);
    assert!(fits(&escaped) && !escaped.is_detail_cut);
    let kept = u32::try_from(escaped.output.len()).unwrap();
    assert_eq!(escaped.next, Some(100 + kept));
}
