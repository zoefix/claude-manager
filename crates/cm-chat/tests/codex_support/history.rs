//! What was seen while the conversation ran is what is read back of it later.

use std::panic::{AssertUnwindSafe, catch_unwind};

use cm_chat::codex::past;
use cm_chat_proto::{
    CardAsk, CardState, ChatImage, ChatItem, ImageType, ItemBody, Timestamp, notice,
};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

use super::player::Player;
use super::turn::Turn;

/// How far the same moment may be apart: one side has the server's time of it, in whole seconds
/// for a turn, the other the time it was heard, up to a second later.
const NEAR_MS: i64 = 4_000;
/// An end nobody told is taken for one so long after the thread was idle. That is heard late too
/// where the computer that recorded had other work.
const UNTOLD_END_MS: i64 = 2_000;

/// What `look` gives, or what it fell with: one that fails leaves the others to be looked at.
pub fn why_it_fails<T>(look: impl FnOnce() -> T) -> Result<T, String> {
    catch_unwind(AssertUnwindSafe(look)).map_err(|panic| {
        let words = panic.downcast_ref::<String>().cloned();
        let plain = panic
            .downcast_ref::<&str>()
            .map(|words| (*words).to_owned());
        words.or(plain).unwrap_or_else(|| "it fell".to_owned())
    })
}

pub fn assert_history_is_what_was_seen(player: &Player<'_>, name: &str) {
    let thread = player.thread();
    let conversation = &player.harness.conversation;
    // Of a long conversation only the newest page is there; its cursor counts the turns before.
    let older = conversation.older_cursor();
    let older: usize = older.map_or(0, |cursor| cursor.parse().expect("a count of turns"));
    let mut turns: Vec<Turn> = player.records.of(thread)[older..].to_vec();
    let is_ended_here = player.is_ended_here();
    if is_ended_here {
        let running = turns.iter_mut().filter(|turn| turn.is_running());
        running.for_each(|turn| turn.set_status("completed"));
    }
    let turns: Vec<Value> = turns
        .iter()
        .map(|turn| player.as_ours(&turn.tell(true)))
        .collect();
    let mut read = past::items(&turns);
    read.retain(|item| !player.untold.contains(&item.id));
    let unread = only_seen(player);
    let has_missed = |item: &ChatItem| matches!(&item.body, ItemBody::Notice { code, .. } if code == notice::EVENTS_LOST);
    assert!(
        !player.harness.items().iter().any(has_missed),
        "{name}: it says that something is missing"
    );
    let mut seen: Vec<ChatItem> = player.harness.items();
    seen.retain(|item| !is_only_live(item) && !unread.contains(&item.id));
    for item in &mut seen {
        // A viewer asks for it apart from the item.
        if let ItemBody::User { reference, .. } = &mut item.body {
            *reference = conversation.reference_of(&item.id).map(str::to_owned);
        }
    }
    // Nobody but the engine knows when it ended a turn.
    let has_time = |item: &ChatItem| {
        !is_ended_here
            || !matches!(
                item.body,
                ItemBody::Notice { .. } | ItemBody::TurnEnd { .. }
            )
    };
    let near = NEAR_MS.max(UNTOLD_END_MS + player.latest_end());
    for (seen, read) in seen
        .iter()
        .zip(&read)
        .filter(|(seen, read)| seen.id == read.id && has_time(seen))
    {
        let apart = seen.at.as_millisecond() - read.at.as_millisecond();
        assert!(apart.abs() <= near, "{name}: {apart} ms apart: {seen:?}");
    }
    let words = |items: Vec<ChatItem>| {
        let items = items
            .into_iter()
            .map(|item| without_what_differs(item, is_ended_here));
        items.map(|item| format!("{item:?}")).collect::<Vec<_>>()
    };
    assert_eq!(words(seen), words(read), "{name}: seen, and read back");
}

/// What is nowhere in the server's history.
fn is_only_live(item: &ChatItem) -> bool {
    match &item.body {
        // What was asked, and what the app itself has to say; but a plan is an item of its own,
        // and so is what is asked in passing.
        ItemBody::Card(card) => {
            !card.ask.is_in_passing() && !matches!(card.ask, CardAsk::PlanReview { .. })
        }
        ItemBody::TaskResult { .. } | ItemBody::Worktree { .. } => true,
        // Only how a turn ended is part of the turn; a compaction and a yes to a plan are items.
        ItemBody::Notice { code, .. } => ![
            notice::TURN_ERROR,
            notice::TURN_STOPPED,
            notice::TURN_INTERRUPTED,
            notice::PLAN_GO_AHEAD,
            "codex_compacted",
        ]
        .contains(&code.as_str()),
        _ => false,
    }
}

/// The ids of what was seen and is not in the history: calls a hook blocked, which never began;
/// items that never ended, though their turn did; what the server's own history was told without,
/// as the inside of a review; and turns the person went back before.
pub(super) fn only_seen(player: &Player<'_>) -> Vec<String> {
    let thread = player.thread();
    let kept = player.records.of(thread);
    // A review is two turns, and what was heard in one of them may be kept in the other.
    let is_kept = |item: &Value| {
        let mut items = kept.iter().flat_map(|turn| &turn.over);
        items.any(|other| other["id"] == item["id"])
    };
    let mut turns: Vec<Value> = blocked(player);
    for turn in kept {
        let left_out = turn.left_out.iter().filter(|item| !is_kept(item));
        let left_out: Vec<Value> = left_out.cloned().collect();
        turns.push(turn_with(turn.root(), &left_out));
        if !turn.is_running() || player.is_ended_here() {
            turns.push(turn_with(turn.root(), &turn.open));
        }
    }
    for turn in player.records.reverted(thread) {
        turns.push(turn.tell(true));
        turns.push(turn_with(turn.root(), &turn.open));
    }
    // Each alone: of several only the newest is taken for one that runs.
    let rows = turns
        .iter()
        .flat_map(|turn| past::items(&[player.as_ours(turn)]));
    rows.map(|item| item.id).collect()
}

pub(super) fn turn_with(id: &str, items: &[Value]) -> Value {
    json!({ "id": id, "items": items, "itemsView": "full", "status": "inProgress" })
}

/// The calls a hook blocked, each as the command it would have been.
fn blocked(player: &Player<'_>) -> Vec<Value> {
    let heard = player
        .heard()
        .filter(|line| line.method() == Some("hook/completed"));
    let runs = heard.map(|line| line.params()).filter(|params| {
        params["run"]["status"] == "blocked" && params["threadId"] == *player.thread()
    });
    runs.map(|params| {
        let call = params["run"]["id"].as_str().unwrap_or_default();
        let call = call.rsplit(':').next().unwrap_or_default();
        let command = json!({ "type": "commandExecution", "id": call, "command": "" });
        turn_with(params["turnId"].as_str().unwrap_or_default(), &[command])
    })
    .collect()
}

/// An item without what only one side can know.
fn without_what_differs(mut item: ChatItem, is_ended_here: bool) -> ChatItem {
    // Where it stands among others and when it was, by this side's count and clock.
    item.order = 0;
    item.at = Timestamp::UNIX_EPOCH;
    if let Some(words) = not_answered(&item.body) {
        item.body = words;
    }
    match &mut item.body {
        ItemBody::User {
            images, from_queue, ..
        } => {
            // The history has where an image is, not what it looks like, nor that it waited.
            images.iter_mut().for_each(|image| *image = some_image());
            *from_queue = false;
        }
        ItemBody::Thinking { ended_at, .. } => forget_time(ended_at),
        ItemBody::Card(card) => {
            if let CardState::Answered { at, .. } = &mut card.state {
                *at = Timestamp::UNIX_EPOCH;
            }
        }
        ItemBody::Tool(call) => {
            // Cards stand between calls only while the conversation runs.
            call.group.clear();
            forget_time(&mut call.ended_at);
            // The server keeps 64 KiB of an output, and does not say that there was more.
            if call.output.as_deref().is_some_and(is_shortened) {
                call.output = None;
                call.output_total = None;
                call.detail = None;
            }
        }
        ItemBody::Notice { params, .. } => {
            // How much went on beside the turn, and which limit was used up, is told apart.
            for name in [notice::TASKS, notice::WINDOW, notice::RESETS_AT] {
                params.remove(name);
            }
        }
        ItemBody::TurnEnd {
            tokens,
            duration_ms,
            ..
        } => {
            // Tokens are told while the turn runs, and nowhere after.
            *tokens = None;
            if is_ended_here {
                *duration_ms = None;
            }
        }
        _ => {}
    }
    item
}

/// What the server does not wait on an answer to, and has none, as the history has it: said, and
/// nothing more.
fn not_answered(body: &ItemBody) -> Option<ItemBody> {
    let ItemBody::Card(card) = body else {
        return None;
    };
    let (text, text_total) = match &card.ask {
        _ if card.state != CardState::Pending => return None,
        CardAsk::PlanReview {
            plan, plan_total, ..
        } => (plan.clone(), *plan_total),
        CardAsk::Question { questions, .. } => {
            let questions = questions.iter().map(|question| {
                let options = question.options.iter();
                let options = options.map(|option| format!("\n- {}", option.label));
                format!("{}{}", question.text, options.collect::<String>())
            });
            (questions.collect::<Vec<_>>().join("\n\n"), None)
        }
        _ => return None,
    };
    Some(ItemBody::Assistant {
        text,
        text_total,
        is_streaming: false,
    })
}

/// Whether the recording has only the beginning of a long text.
fn is_shortened(text: &str) -> bool {
    text.contains("…(+")
}

/// Whether it ended counts; when, was looked at with the rest of the times.
fn forget_time(time: &mut Option<Timestamp>) {
    if time.is_some() {
        *time = Some(Timestamp::UNIX_EPOCH);
    }
}

fn some_image() -> ChatImage {
    ChatImage {
        id: String::new(),
        media_type: ImageType::Png,
        bytes: 0,
        thumbnail: None,
    }
}
