//! A lead's `read` of several tasks at once, as a new pilot reads what it takes over.

use cm_proto::CrewTaskState;
use pretty_assertions::assert_eq;
use serde_json::json;

use super::fixture;

/// 09JFB2J1.
#[tokio::test(start_paused = true)]
async fn read_takes_up_to_ten_tasks_in_short() {
    let fixture = fixture().await;
    let (asking, asked) = fixture.playing("Codex").await;
    let question = json!({"question": "Which font?", "options": ["Inter", "System"]});
    fixture.member(&asking, "ask", question).await.unwrap();
    asked.turn_ended("I need the font before I go on.").await;
    fixture.until(&asking, CrewTaskState::Asking).await;
    let (done, reported) = fixture.playing("Front").await;
    let report =
        json!({"standing": "done", "conclusion": "Login works.", "for_lead": "Merge it after CI."});
    fixture.member(&done, "report", report).await.unwrap();
    reported.turn_ended("All set.").await;
    fixture.until(&done, CrewTaskState::Done).await;

    let read = fixture
        .lead("read", json!({"tasks": [asking, done, "tzzzzz"]}))
        .await
        .unwrap();
    let rows = read["tasks"].as_array().unwrap();
    assert_eq!(rows.len(), 3);
    let text = |row: usize, field: &str| rows[row][field].as_str().unwrap_or_default().to_owned();
    assert_eq!(rows[0]["id"], asking.as_str());
    assert!(text(0, "question").contains("Which font?"), "{read}");
    assert!(text(0, "last_words").contains("I need the font"), "{read}");
    assert!(rows[0].get("spec").is_none(), "a short read: {read}");
    assert!(text(1, "summary").contains("Login works."), "{read}");
    assert!(text(1, "for_lead").contains("Merge it after CI."), "{read}");
    assert!(text(1, "last_words").contains("All set."), "{read}");
    assert!(text(2, "error").contains("no task"), "{read}");
    assert!(read["about_text"].is_string() && read["next"].is_string());

    let eleven: Vec<&str> = std::iter::repeat_n(asking.as_str(), 11).collect();
    let refused = fixture
        .lead("read", json!({"tasks": eleven}))
        .await
        .unwrap_err();
    assert!(refused.contains("1 to 10"), "{refused}");
    let both = json!({"task": asking, "tasks": [done]});
    let refused = fixture.lead("read", both).await.unwrap_err();
    assert!(refused.contains("give task, or tasks"), "{refused}");
    let whole = fixture.lead("read", json!({"task": done})).await.unwrap();
    assert_eq!(whole["spec"], "All of it.");
}
