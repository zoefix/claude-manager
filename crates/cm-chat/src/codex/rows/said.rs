//! What is said: a person's messages, the model's words and plans, and what it thinks.

use cm_chat_proto::limits::{bound_text, cut_bytes, is_valid_key, one_line};
use cm_chat_proto::{ChatImage, ImageType, ItemBody};
use serde_json::Value;

use super::{Official, Row};
use crate::codex::wire::{list, text};
use crate::codex::{RELAYED_KEY, in_passing, plan, slash};
use crate::conversation::BlockKind;
use crate::translate::user_body;

/// Where the pictures of the app's own messages are kept, a folder for each conversation in it.
const IMAGES_FOLDER: &str = "codex-images";
/// How the id of any other picture starts, as Claude's do: its message and its place there follow.
const OF_MESSAGE: &str = "i-";
/// The last place the relay reads a picture from.
const MAX_PICTURES: usize = 100;

/// `userMessage`.
pub(super) fn message(item: &Official<'_>) -> Option<Row> {
    let turn = item.place.turn;
    let reference = item.place.is_opening.then(|| turn.to_owned());
    if plan::is_yes(item.item) {
        let mut yes = plan::yes();
        if item.place.is_opening {
            plan::name_turn(&mut yes, turn);
        }
        return Some(Row {
            reference,
            ..item.row(yes)
        });
    }
    let (words, images) = content_of(item.text("id"), list(item.item, "content"));
    if words.trim().is_empty() && images.is_empty() {
        return None;
    }
    let words = slash::typed(&words, item.place.is_review)
        .unwrap_or_else(|| in_passing::shown(&words).into_owned());
    let mut body = user_body(&words, images, false);
    mark_relayed(&mut body, item.text("clientId"));
    let mut full = None;
    if let ItemBody::User { text_total, .. } = &body {
        full = text_total.map(|_| words);
    }
    Some(Row {
        full,
        reference,
        ..item.row(body)
    })
}

/// Says of a message sent under `key` that nobody wrote it, where the app itself says something
/// for another conversation.
pub(crate) fn mark_relayed(body: &mut ItemBody, key: &str) {
    if let ItemBody::User { is_automatic, .. } = body {
        *is_automatic |= key.starts_with(RELAYED_KEY);
    }
}

/// What the person wrote in `message`, for them to write again: nothing of a yes to a plan, which
/// took no words of theirs.
pub fn typed_in(message: &Value) -> String {
    if plan::is_yes(message) {
        return String::new();
    }
    let parts = list(message, "content");
    let words: Vec<&str> = parts.iter().filter_map(|part| text(part, "text")).collect();
    let words = slash::with_skills(parts, words.join("\n"));
    slash::typed(&words, false).unwrap_or_else(|| in_passing::shown(&words).into_owned())
}

/// The words of message `id`, those of each part on lines of their own, and its pictures. Anything
/// else stands among the words by its name.
fn content_of(id: &str, parts: &[Value]) -> (String, Vec<ChatImage>) {
    let mut words = Vec::new();
    let mut images = Vec::new();
    let mut place = 0;
    let is_typed = |name: &str| {
        let mut typed = parts.iter().filter_map(|part| text(part, "text"));
        typed.any(|words| words.contains(name))
    };
    for part in parts {
        let kind = text(part, "type").unwrap_or_default();
        let name = text(part, "name").unwrap_or_default();
        let path = text(part, "path").unwrap_or_default();
        let said = match kind {
            // A skill has its place before the words.
            "" | "skill" => continue,
            "text" => text(part, "text").unwrap_or_default().to_owned(),
            "mention" => format!("@{name}"),
            "localImage" | "image" => {
                place += 1;
                match picture(part, id, place - 1) {
                    Some(image) => {
                        images.push(image);
                        continue;
                    }
                    None => file_name(path).unwrap_or_else(|| format!("[{kind}]")),
                }
            }
            "localAudio" => file_name(path).unwrap_or_else(|| format!("[{kind}]")),
            kind => format!("[{}]", one_line(kind)),
        };
        // The terminal has it in the text as well.
        let is_told = kind == "mention" && is_typed(&said);
        if !said.is_empty() && !is_told {
            words.push(said);
        }
    }
    (slash::with_skills(parts, words.join("\n")), images)
}

/// The picture at `place` among those of `message`, by an id [`recorded_picture`] finds it by.
fn picture(part: &Value, message: &str, place: usize) -> Option<ChatImage> {
    let path = text(part, "path").unwrap_or_default();
    let url = text(part, "url").unwrap_or_default();
    let kind = match url.strip_prefix("data:image/") {
        Some(data) => data.split(';').next()?,
        None => path.rsplit_once('.')?.1,
    };
    let media_type = match kind.to_ascii_lowercase().as_str() {
        "png" => ImageType::Png,
        "jpg" | "jpeg" => ImageType::Jpeg,
        "gif" => ImageType::Gif,
        "webp" => ImageType::Webp,
        _ => return None,
    };
    let id = own_id(path).map_or_else(|| format!("{OF_MESSAGE}{message}-{place}"), str::to_owned);
    (place < MAX_PICTURES && is_valid_key(&id)).then_some(ChatImage {
        id,
        media_type,
        bytes: 0,
        thumbnail: None,
    })
}

/// The id of the picture at `path` where the app keeps its own: its file goes by that.
fn own_id(path: &str) -> Option<&str> {
    let mut names = path.rsplit('/');
    let (file, _, folder) = (names.next()?, names.next()?, names.next()?);
    let (id, _) = file.rsplit_once('.')?;
    (folder == IMAGES_FOLDER && is_valid_key(id)).then_some(id)
}

/// Where the server's own record has the picture viewers know as `id`: by the name the app gave
/// it, or else the id of its message, and which of that one's pictures it is.
pub fn recorded_picture(id: &str) -> Option<(&str, u32)> {
    let of_message = id.strip_prefix(OF_MESSAGE);
    match of_message.and_then(|place| place.rsplit_once('-')) {
        _ if !is_valid_key(id) => None,
        Some((message, place)) => Some((message, place.parse().ok()?)),
        None => Some((id, 0)),
    }
}

fn file_name(path: &str) -> Option<String> {
    let name = path.rsplit('/').find(|name| !name.is_empty())?;
    Some(format!("[{}]", one_line(name)))
}

/// `agentMessage` and `plan`.
pub(super) fn reply(item: &Official<'_>) -> Option<Row> {
    block(item, BlockKind::Text, &told_by(item.item))
}

/// The words of `agentMessage` and `plan`. What the model asks in passing is in the text already;
/// only a question that is not is added to it.
pub(crate) fn told_by(item: &Value) -> String {
    let told = text(item, "text").unwrap_or_default();
    let questions = list(item, "questions")
        .iter()
        .filter_map(question_of)
        .filter(|(title, _)| !told.contains(title))
        .map(|(_, question)| question);
    let parts: Vec<String> = std::iter::once(told.to_owned())
        .chain(questions)
        .filter(|part| !part.is_empty())
        .collect();
    parts.join("\n\n")
}

/// A question's title, and all of it.
fn question_of(question: &Value) -> Option<(&str, String)> {
    let title = text(question, "title").filter(|title| !title.is_empty())?;
    let options = list(question, "options").iter().filter_map(Value::as_str);
    Some((title, question_lines(title, options)))
}

/// A question as the server writes one: a line for each option.
pub(crate) fn question_lines<'a>(title: &str, options: impl Iterator<Item = &'a str>) -> String {
    let options = options.map(|option| format!("\n- {option}"));
    std::iter::once(title.to_owned()).chain(options).collect()
}

/// `reasoning`: its summary. The rest of it is not for people.
pub(super) fn thoughts(item: &Official<'_>) -> Option<Row> {
    let parts: Vec<&str> = list(item.item, "summary")
        .iter()
        .filter_map(Value::as_str)
        .filter(|part| !part.is_empty())
        .collect();
    block(item, BlockKind::Thinking, &parts.join("\n\n"))
}

fn block(item: &Official<'_>, kind: BlockKind, words: &str) -> Option<Row> {
    if words.is_empty() {
        return None;
    }
    let is_open = item.ended().is_none() && !item.place.is_over;
    let ended_at = item.ended().or(item.began()).filter(|_| !is_open);
    let (in_item, in_full) = kind.limits();
    let shown = bound_text(words, in_item, in_full);
    let full = shown.total.map(|_| cut_bytes(words, in_full).to_owned());
    let mut body = kind.body(shown.text, shown.total, ended_at);
    // An old record may be over without a time.
    if let ItemBody::Assistant { is_streaming, .. } | ItemBody::Thinking { is_streaming, .. } =
        &mut body
    {
        *is_streaming = is_open;
    }
    Some(Row {
        full,
        ..item.row(body)
    })
}

#[cfg(test)]
mod tests {
    use cm_chat_proto::limits::{
        MAX_ASSISTANT_BYTES, MAX_ASSISTANT_ITEM_BYTES, MAX_THINKING_BYTES, MAX_THINKING_ITEM_BYTES,
        MAX_USER_ITEM_BYTES,
    };
    use pretty_assertions::assert_eq;
    use serde_json::json;

    use super::*;
    use crate::codex::rows::tests::{OVER, RUNS, TURN, item, only, open, time};
    use crate::codex::rows::{Place, rows_of};

    const USER: &str = "01a2a272-045b-7531-8699-98c8ec0c4ac9";

    fn typed(words: &str) -> Value {
        json!({ "type": "text", "text": words, "text_elements": [] })
    }

    fn sent(content: Value) -> Value {
        item(
            "userMessage",
            USER,
            json!({ "clientId": null, "content": content }),
        )
    }

    /// Its text and its pictures.
    fn shown(content: Value) -> (String, Vec<ChatImage>) {
        match only(&sent(content), RUNS).body {
            ItemBody::User { text, images, .. } => (text, images),
            other => panic!("no message: {other:?}"),
        }
    }

    fn picture(id: &str, media_type: ImageType) -> ChatImage {
        ChatImage {
            id: id.to_owned(),
            media_type,
            bytes: 0,
            thumbnail: None,
        }
    }

    #[test]
    fn a_message_is_the_persons_words() {
        let given = sent(json!([typed("hi")]));
        let row = only(&given, RUNS);
        assert_eq!((row.id.as_str(), row.at), (USER, Some(time(0))));
        assert_eq!((&row.full, &row.reference), (&None, &None));
        assert_eq!(row.body, user_body("hi", Vec::new(), false));
        let opening = Place {
            is_opening: true,
            ..OVER
        };
        let first = only(&given, opening);
        assert_eq!(first.reference.as_deref(), Some(TURN));
        assert_eq!(first.body, row.body);
        assert_eq!(
            shown(json!([typed("one"), typed(""), typed("two")])).0,
            "one\ntwo"
        );
    }

    #[test]
    fn a_yes_to_a_plan_is_told_in_the_apps_own_words() {
        let opening = Place {
            is_opening: true,
            ..RUNS
        };
        let yes = sent(json!([typed("Implement the plan.")]));
        let row = only(&yes, RUNS);
        assert_eq!((row.id.as_str(), row.at), (USER, Some(time(0))));
        assert_eq!((row.body, row.reference), (plan::yes(), None));

        let row = only(&yes, opening);
        let mut named = plan::yes();
        plan::name_turn(&mut named, TURN);
        assert_eq!(row.body, named);
        assert_eq!(row.reference.as_deref(), Some(TURN));
        let more = "Implement the plan. Then test it.";
        assert_eq!(shown(json!([typed(more)])).0, more);
    }

    #[test]
    fn only_what_the_person_wrote_is_there_to_write_again() {
        let again = |content: Value| typed_in(&sent(content));
        let shot = json!({ "type": "localImage", "path": "/home/lab/work/shot.png" });
        let skill = json!({ "type": "skill", "name": "tidy", "path": "/home/lab/skills/tidy" });
        let written = json!([typed("$tidy this"), shot, skill, typed("and that")]);
        assert_eq!(again(written), "$tidy this\nand that");
        let picked = json!({ "type": "skill", "name": "deck", "path": "/home/lab/skills/deck" });
        assert_eq!(again(json!([picked, typed("of this")])), "/deck of this");
        let commit = "Review the code changes introduced by commit 1234567. Provide prioritized, \
                      actionable findings.";
        assert_eq!(again(json!([typed(commit)])), "/review commit 1234567");

        assert_eq!(again(json!([typed("Implement the plan.")])), "");
        let more = "Implement the plan. Then test it.";
        assert_eq!(again(json!([typed(more)])), more);
        let answer = r#"[{"questionItemId":"q1","question":"Which one?","answer":"The first"}]"#;
        let tag = "send_user_message_question_reply";
        let given = format!("<{tag}>{answer}</{tag}>");
        assert_eq!(again(json!([typed(&given)])), "The first");
        assert_eq!(again(Value::Null), "");
    }

    #[test]
    fn the_apps_own_pictures_come_by_their_id() {
        let own = |name: &str| {
            let path = format!("/home/lab/cm/codex-images/t1/{name}");
            json!({ "type": "localImage", "path": path })
        };
        let content = json!([
            typed("[Image #1] look at these [Image #2]"),
            own("ab_12-c.png"),
            own("img-2.jpeg"),
            own("img-3.webp"),
            own("img-4.gif"),
        ]);
        let pictures = vec![
            picture("ab_12-c", ImageType::Png),
            picture("img-2", ImageType::Jpeg),
            picture("img-3", ImageType::Webp),
            picture("img-4", ImageType::Gif),
        ];
        assert_eq!(shown(content), ("look at these ".to_owned(), pictures));
        let alone = shown(json!([own("a.png")]));
        assert_eq!(alone, (String::new(), vec![picture("a", ImageType::Png)]));
    }

    /// Such as what was put into the terminal's `codex`: found again by its message and its place.
    #[test]
    fn any_other_picture_comes_by_its_place_in_the_message() {
        let content = json!([
            { "type": "localImage", "detail": null, "path": "/home/lab/work/shot.png" },
            typed("[Image #1] look"),
            { "type": "localImage", "path": "/home/lab/cm/codex-images/t1/notes.txt" },
            { "type": "localImage", "path": "/home/lab/cm/codex-images/t1/ab-1.png" },
            { "type": "localImage", "path": "/home/lab/cm/codex-images/t1/odd name.JPG" },
            { "type": "image", "url": "data:image/webp;base64,UklGRg==", "detail": "original" },
        ]);
        let pictures = [
            (format!("i-{USER}-0"), ImageType::Png, (USER, 0)),
            ("ab-1".to_owned(), ImageType::Png, ("ab-1", 0)),
            (format!("i-{USER}-3"), ImageType::Jpeg, (USER, 3)),
            (format!("i-{USER}-4"), ImageType::Webp, (USER, 4)),
        ];
        let (words, images) = shown(content);
        assert_eq!(words, "look\n[notes.txt]");
        assert_eq!(images.len(), pictures.len());
        for (image, (id, media_type, place)) in images.iter().zip(&pictures) {
            assert_eq!(*image, picture(id, *media_type));
            assert_eq!(recorded_picture(id), Some(*place));
        }
    }

    #[test]
    fn a_picture_is_looked_for_only_by_an_id_it_can_have() {
        assert_eq!(recorded_picture("img-0a1b"), Some(("img-0a1b", 0)));
        assert_eq!(recorded_picture("i-a-b-12"), Some(("a-b", 12)));
        for id in ["", "../a", "i-a/b-0", "i-a-b", "i-a--1x", "i-a-99999999999"] {
            assert_eq!(recorded_picture(id), None, "{id}");
        }
    }

    #[test]
    fn any_other_part_stands_in_the_words_by_its_name() {
        let content = json!([
            typed("look"),
            { "type": "localImage", "path": "/home/lab/work/notes.txt" },
            { "type": "localImage", "path": "" },
            { "type": "image", "url": "https://example.com/shot.png" },
            { "type": "image", "url": "data:image/svg+xml;base64,PHN2Zz4=" },
            { "type": "image", "imageRef": { "id": "one" } },
            { "type": "localAudio", "path": "/home/lab/work/memo.wav" },
            { "type": "a kind\nof later on", "name": "x" },
            { "name": "of no kind" },
        ]);
        let words = "look\n[notes.txt]\n[localImage]\n[image]\n[image]\n[image]\n\
                     [memo.wav]\n[a kind]";
        assert_eq!(shown(content), (words.to_owned(), Vec::new()));
    }

    #[test]
    fn a_skill_or_a_mention_is_named_once() {
        let skill = json!({ "type": "skill", "name": "tidy", "path": "/home/lab/skills/tidy" });
        let mention = json!({ "type": "mention", "name": "notes", "path": "app://notes" });
        let both = json!([typed("$tidy this"), skill, mention]);
        assert_eq!(shown(both).0, "$tidy this\n@notes");
        assert_eq!(shown(json!([skill])).0, "/tidy");
        assert_eq!(shown(json!([skill, typed("this")])).0, "/tidy this");
    }

    #[test]
    fn a_message_of_nothing_has_no_row() {
        for content in [
            json!([]),
            json!(null),
            json!("hi"),
            json!([typed(" \n")]),
            json!([3, {}]),
        ] {
            assert_eq!(rows_of(&sent(content.clone()), RUNS), [], "{content}");
        }
    }

    #[test]
    fn a_long_message_is_whole_beside_the_item() {
        let words = "字".repeat(MAX_USER_ITEM_BYTES);
        let row = only(&sent(json!([typed(&words)])), RUNS);
        let ItemBody::User {
            text, text_total, ..
        } = &row.body
        else {
            panic!("no message: {:?}", row.body);
        };
        assert!(text.len() <= MAX_USER_ITEM_BYTES);
        assert_eq!(*text_total, Some(words.len() as u32));
        assert_eq!(row.full, Some(words));
    }

    /// Going back to before a review starts at its message, as at any other.
    #[test]
    fn a_review_is_known_by_the_command_that_asked_for_it() {
        let current = "Review the current code changes (staged, unstaged, and untracked files) and \
                       provide prioritized findings.";
        let asked = |words: &str, is_review: bool| {
            let place = Place {
                is_opening: true,
                is_review,
                ..RUNS
            };
            let row = only(&sent(json!([typed(words)])), place);
            assert_eq!(row.reference.as_deref(), Some(TURN));
            row.body
        };
        let review = user_body("/review", Vec::new(), false);
        assert_eq!(asked(current, true), review);
        assert_eq!(asked(current, false), review);
        let own = user_body("/review look for races", Vec::new(), false);
        assert_eq!(asked("look for races", true), own);
        let words = user_body("look for races", Vec::new(), false);
        assert_eq!(asked("look for races", false), words);
    }

    fn answered(kind: &str, words: &str, questions: Value) -> Value {
        let fields = json!({
            "moderation": null,
            "text": words,
            "phase": null,
            "memoryCitation": null,
            "delivery": null,
            "questions": questions,
            "fileEnvironment": null,
        });
        item(kind, "m0", fields)
    }

    fn assistant(text: &str, is_streaming: bool) -> ItemBody {
        ItemBody::Assistant {
            text: text.to_owned(),
            text_total: None,
            is_streaming,
        }
    }

    #[test]
    fn a_reply_or_a_plan_is_the_models_words() {
        for kind in ["agentMessage", "plan"] {
            let given = answered(kind, "# Add a greeting\n", Value::Null);
            let row = only(&given, RUNS);
            assert_eq!(row, only(&given, OVER));
            assert_eq!((row.id, row.at), (format!("m0@{TURN}"), Some(time(0))));
            assert_eq!(row.body, assistant("# Add a greeting\n", false));
            let half = open(answered(kind, "# Add", Value::Null));
            assert_eq!(only(&half, RUNS).body, assistant("# Add", true));
            assert_eq!(only(&half, OVER).body, assistant("# Add", false));
            assert_eq!(rows_of(&open(answered(kind, "", Value::Null)), RUNS), []);
        }
    }

    #[test]
    fn a_question_in_passing_is_told_once() {
        let questions = json!([
            { "title": "Which colour should the page have?", "options": ["Blue", "Red"] },
            { "title": "What is it called?", "options": null },
        ]);
        let whole = "Which colour should the page have?\n- Blue\n- Red\n\nWhat is it called?";
        for words in [
            whole,
            "",
            "Which colour should the page have?\n- Blue\n- Red",
        ] {
            let row = only(&answered("agentMessage", words, questions.clone()), RUNS);
            assert_eq!(row.body, assistant(whole, false), "{words}");
        }
        let odd = json!([{ "title": "" }, { "options": ["Blue"] }, "words", null]);
        let row = only(&answered("agentMessage", "hello", odd), RUNS);
        assert_eq!(row.body, assistant("hello", false));
    }

    fn thought(summary: Value) -> Value {
        item(
            "reasoning",
            "rs1",
            json!({ "summary": summary, "content": ["raw words"] }),
        )
    }

    #[test]
    fn thinking_is_its_summary() {
        let given = thought(json!(["**First**\n\nlooking", "", "**Second**\n\nwriting"]));
        let row = only(&given, RUNS);
        assert_eq!(row, only(&given, OVER));
        assert_eq!(
            row.body,
            ItemBody::Thinking {
                text: "**First**\n\nlooking\n\n**Second**\n\nwriting".to_owned(),
                text_total: None,
                is_streaming: false,
                ended_at: Some(time(11)),
            }
        );
        for nothing in [json!([]), json!([""]), json!(null), json!([7])] {
            assert_eq!(rows_of(&open(thought(nothing)), RUNS), []);
        }
    }

    #[test]
    fn what_is_said_ends_with_its_turn_at_the_latest() {
        let half = open(thought(json!(["looking"])));
        let state_in = |given: &Value, place| match only(given, place).body {
            ItemBody::Thinking {
                is_streaming,
                ended_at,
                ..
            } => (is_streaming, ended_at),
            other => panic!("no thinking: {other:?}"),
        };
        assert_eq!(state_in(&half, RUNS), (true, None));
        assert_eq!(state_in(&half, OVER), (false, Some(time(0))));
        let mut timeless = half;
        timeless["startedAtMs"] = Value::Null;
        assert_eq!(state_in(&timeless, OVER), (false, None));
    }

    #[test]
    fn long_words_are_kept_beside_the_item_as_far_as_claudes_are() {
        let words = "字".repeat(MAX_ASSISTANT_BYTES);
        let reply = only(&answered("agentMessage", &words, Value::Null), RUNS);
        let thinking = only(&thought(json!([words])), RUNS);
        for (row, in_item, in_full) in [
            (reply, MAX_ASSISTANT_ITEM_BYTES, MAX_ASSISTANT_BYTES),
            (thinking, MAX_THINKING_ITEM_BYTES, MAX_THINKING_BYTES),
        ] {
            let full = cut_bytes(&words, in_full);
            assert_eq!(row.full.as_deref(), Some(full));
            let (ItemBody::Assistant {
                text, text_total, ..
            }
            | ItemBody::Thinking {
                text, text_total, ..
            }) = &row.body
            else {
                panic!("no words: {:?}", row.body);
            };
            assert_eq!(text, cut_bytes(&words, in_item));
            assert_eq!(*text_total, Some(full.len() as u32));
        }
    }
}
