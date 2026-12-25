//! What the server warns of: said in the conversation, in its own words, and once.

mod codex_bed;

use cm_chat::codex::CodexStart;
use cm_chat::conversation::PersonMessages;
use cm_chat_proto::{ItemBody, notice};
use codex_bed::{Bed, MAIN, SUB, config, names_the_subagent, opened, person};
use pretty_assertions::assert_eq;
use serde_json::json;

const TURN: &str = "turn-0000000000000001";
const IGNORED: &str = "Codex is ignoring 1 unrecognized configuration setting.";

fn warn(bed: &mut Bed, thread: &str, message: &str) {
    let params = json!({ "threadId": thread, "message": message });
    bed.note("warning", params);
}

/// The warnings the conversation shows, each with words for who does not know its code.
fn warnings(bed: &Bed) -> Vec<String> {
    let told = bed.items().into_iter().filter_map(|item| {
        let ItemBody::Notice { code, params } = item.body else {
            return None;
        };
        let words = params.get(notice::DETAIL).cloned().unwrap_or_default();
        let is_told = item.fallback.is_some_and(|told| told.contains(&words));
        (code == "codex_warning" && is_told).then_some(words)
    });
    told.collect()
}

#[test]
fn a_warning_stands_in_the_conversation_once() {
    let mut bed = Bed::open();
    warn(&mut bed, MAIN, IGNORED);
    bed.runs("first", TURN);
    warn(&mut bed, MAIN, IGNORED);
    warn(&mut bed, MAIN, "The disk is nearly full.");
    bed.turn_ended(MAIN, TURN, "completed");
    bed.come_back("idle", json!([]));
    warn(&mut bed, MAIN, IGNORED);
    assert_eq!(warnings(&bed), [IGNORED, "The disk is nearly full."]);
}

/// Some come before the answer that opens the conversation.
#[test]
fn a_warning_from_before_it_was_open_is_not_lost() {
    let mut bed = Bed::with(config(CodexStart::New, PersonMessages::AfterTurn));
    bed.connect();
    warn(&mut bed, MAIN, IGNORED);
    assert!(warnings(&bed).is_empty());
    bed.answer("thread/start", opened(MAIN, "idle", None));
    assert_eq!(warnings(&bed), [IGNORED]);
}

#[test]
fn what_nobody_can_do_anything_about_is_not_said() {
    let mut bed = Bed::open();
    bed.send("first");
    let turn = json!({ "turn": { "id": TURN, "status": "inProgress", "items": [] } });
    let asked = bed.answer("turn/start", turn);
    // The app switched that on itself.
    let own = "Under-development features enabled: default_mode_request_user_input. And so on.";
    warn(&mut bed, MAIN, own);
    bed.turn_started(MAIN, TURN);
    bed.whole(MAIN, TURN, &person("item-0000000000000001", &asked));
    bed.whole(MAIN, TURN, &names_the_subagent());
    warn(&mut bed, SUB, IGNORED);
    warn(&mut bed, "somebody-elses", IGNORED);
    warn(&mut bed, MAIN, "");
    assert_eq!(warnings(&bed), Vec::<String>::new());
}
