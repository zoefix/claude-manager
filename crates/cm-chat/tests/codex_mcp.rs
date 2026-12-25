//! The MCP servers of a Codex conversation in the desktop's panel: how each stands for real, also
//! where nobody tells, and what becomes of the button that connects them again.

mod codex_bed;

use cm_chat::codex::CodexFact;
use cm_chat_proto::desktop::{DesktopMcpServer, DesktopOutcomeResult};
use codex_bed::{Bed, MAIN};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

const LIST: &str = "mcpServerStatus/list";
const RELOAD: &str = "config/mcpServer/reload";
const TURN: &str = "turn-0000000000000001";
const DONE: Option<(DesktopOutcomeResult, String)> =
    Some((DesktopOutcomeResult::Done, String::new()));

/// A question of the engine's: the server it is about, or `all`, and its id.
type Question = (String, Value);

fn failed(why: &str) -> Option<(DesktopOutcomeResult, String)> {
    Some((DesktopOutcomeResult::Failed, why.to_owned()))
}

fn told_why(bed: &mut Bed, name: &str, status: &str, error: Option<&str>) {
    let told = json!({
        "threadId": MAIN,
        "name": name,
        "environmentId": null,
        "status": status,
        "durationMs": null,
        "error": error,
        "failureReason": null,
    });
    bed.note("mcpServer/startupStatus/updated", told);
}

fn told(bed: &mut Bed, name: &str, status: &str) {
    told_why(bed, name, status, None);
}

/// One with these servers, each of which was told to have come to its state.
fn with(servers: &[(&str, &str)]) -> Bed {
    let mut bed = Bed::open();
    for (name, status) in servers {
        told(&mut bed, name, "starting");
        told(&mut bed, name, status);
    }
    bed
}

/// An entry of the official list. One that is connected has two tools.
fn entry(name: &str, status: &str) -> Value {
    let tools = match status {
        "connected" => json!({ "who": { "name": "who" }, "nap": { "name": "nap" } }),
        _ => json!({}),
    };
    json!({
        "name": name,
        "environmentId": null,
        "runtimeStatus": status,
        "pluginId": null,
        "httpOrigin": null,
        "httpUrl": null,
        "serverInfo": null,
        "tools": tools,
        "toolsError": null,
        "resources": [],
        "resourceTemplates": [],
        "authStatus": "unsupported",
    })
}

fn questions(bed: &mut Bed) -> Vec<Question> {
    let mut questions = Vec::new();
    while bed.is_asked(LIST) {
        let (id, about) = bed.asked(LIST);
        assert_eq!(about["threadId"], MAIN);
        assert_eq!(about["detail"], "toolsAndAuthOnly");
        let name = about["serverName"].as_str().unwrap_or("all");
        questions.push((name.to_owned(), id));
    }
    questions
}

/// The panel is open: what the engine asks now.
fn look(bed: &mut Bed) -> Vec<Question> {
    bed.press(json!({ "kind": "refresh", "what": "mcp" }));
    questions(bed)
}

fn names(questions: &[Question]) -> Vec<&str> {
    questions.iter().map(|(name, _)| name.as_str()).collect()
}

/// The only question there is.
fn only(questions: Vec<Question>, name: &str) -> Question {
    assert_eq!(names(&questions), [name]);
    questions.into_iter().next().expect("a question")
}

fn answer(bed: &mut Bed, question: &Question, entries: &[&Value]) {
    let list = json!({ "data": entries, "nextCursor": null });
    bed.hear(json!({ "id": question.1, "result": list }));
}

fn refuse(bed: &mut Bed, question: &Question, why: &str) {
    bed.hear(json!({ "id": question.1, "error": { "code": -32603, "message": why } }));
}

fn row(server: DesktopMcpServer) -> String {
    let mut row = format!("{} {:?}", server.name, server.status).to_lowercase();
    if let Some(tools) = server.tools {
        row.push_str(&format!(" {tools}"));
    }
    if !server.error.is_empty() {
        row.push_str(&format!(": {}", server.error));
    }
    row
}

/// What the panel lists; none while it says that it does not know yet.
fn servers(bed: &Bed) -> Option<Vec<String>> {
    let servers = bed.conversation.chat_desktop().mcp_servers?;
    Some(servers.into_iter().map(row).collect())
}

fn shown(bed: &Bed) -> Vec<String> {
    servers(bed).expect("servers that are known")
}

fn reconnect(bed: &mut Bed, server: &str) -> String {
    bed.press(json!({ "kind": "reconnectMcp", "server": server }))
}

#[test]
fn what_nobody_told_is_asked_for_while_somebody_looks() {
    let mut bed = Bed::open();
    assert_eq!(servers(&bed), None);
    told(&mut bed, "notes", "starting");
    told(&mut bed, "notes", "ready");
    assert_eq!(shown(&bed), ["notes connected"]);
    bed.wait(600_000);
    assert!(bed.has_nothing_to_send(), "nobody looks");

    let asked = look(&mut bed);
    assert_eq!(names(&asked), ["notes", "all"]);
    let notes = entry("notes", "connected");
    answer(&mut bed, &asked[0], &[&notes]);
    assert_eq!(shown(&bed), ["notes connected 2"]);
    answer(&mut bed, &asked[1], &[&notes, &entry("off", "disabled")]);
    assert_eq!(shown(&bed), ["notes connected 2", "off disabled"]);

    // The panel says every few seconds that it is open.
    let revision = bed.conversation.desktop_revision();
    for _ in 0..7 {
        bed.wait(4_000);
        assert_eq!(look(&mut bed), []);
    }
    bed.wait(4_000);
    let asked = only(look(&mut bed), "notes");
    answer(&mut bed, &asked, &[&notes]);
    assert_eq!(bed.conversation.desktop_revision(), revision);
    bed.wait(600_000);
    assert!(bed.has_nothing_to_send(), "nobody looks any more");
}

#[test]
fn a_server_that_ended_without_a_word_is_shown_so() {
    let mut bed = with(&[("notes", "ready")]);
    let asked = look(&mut bed);
    let notes = entry("notes", "connected");
    answer(&mut bed, &asked[0], &[&notes]);
    answer(&mut bed, &asked[1], &[&notes]);

    bed.wait(30_000);
    let asked = only(look(&mut bed), "notes");
    let mut ended = notes;
    ended["runtimeStatus"] = json!("failed");
    answer(&mut bed, &asked, &[&ended]);
    assert_eq!(shown(&bed), ["notes failed"]);
    // It stays so until all of them are loaded anew.
    bed.wait(600_000);
    assert_eq!(look(&mut bed), []);
}

#[test]
fn why_a_server_failed_stays_as_it_was_told() {
    let mut bed = Bed::open();
    told_why(&mut bed, "dies", "failed", Some("`dies` failed to start"));
    told_why(&mut bed, "locked", "failed", Some("sign in to locked"));
    let asked = look(&mut bed);
    assert_eq!(names(&asked), ["dies", "locked", "all"]);
    let mut dies = entry("dies", "failed");
    dies["toolsError"] = json!("handshaking: connection closed");
    let mut locked = entry("locked", "authenticationRequired");
    locked["toolsError"] = json!("Transport [a::b<c::d>] error: Auth required");
    answer(&mut bed, &asked[0], &[&dies]);
    answer(&mut bed, &asked[1], &[&locked]);
    assert_eq!(
        shown(&bed),
        ["dies failed: `dies` failed to start", "locked needsauth"]
    );
}

#[test]
fn a_conversation_that_is_taken_up_learns_its_servers_by_asking() {
    let mut bed = Bed::resumed("idle", json!([]));
    let asked = only(look(&mut bed), "all");
    assert_eq!(servers(&bed), None);
    let mut dies = entry("dies", "failed");
    dies["toolsError"] = json!("connection closed");
    let entries = [dies, entry("notes", "connected"), entry("off", "disabled")];
    answer(&mut bed, &asked, &entries.each_ref());
    assert_eq!(
        shown(&bed),
        [
            "dies failed: connection closed",
            "notes connected 2",
            "off disabled"
        ]
    );

    let mut bed = Bed::resumed("idle", json!([]));
    let asked = only(look(&mut bed), "all");
    answer(&mut bed, &asked, &[]);
    assert_eq!(servers(&bed), Some(Vec::new()), "it has none");
}

#[test]
fn all_of_them_are_asked_for_once_none_starts_any_more() {
    let mut bed = with(&[("notes", "ready")]);
    told(&mut bed, "slow", "starting");
    assert_eq!(names(&look(&mut bed)), ["notes"]);
    told(&mut bed, "slow", "failed");
    let asked = look(&mut bed);
    assert_eq!(names(&asked), ["slow", "all"]);

    // One that never answers keeps the official server busy for long.
    bed.wait(25_000);
    assert_eq!(look(&mut bed), []);
    refuse(&mut bed, &asked[1], "failed to reload config: …");
    assert_eq!(shown(&bed), ["notes connected", "slow failed"]);
    let all = only(look(&mut bed), "all");
    refuse(&mut bed, &all, "failed to reload config: …");
    bed.wait(4_000);
    assert_eq!(names(&look(&mut bed)), Vec::<&str>::new(), "not that soon");
    bed.wait(6_000);
    assert!(names(&look(&mut bed)).contains(&"all"));
}

#[test]
fn a_list_that_took_long_takes_nothing_back_that_was_heard_since() {
    let mut bed = with(&[("notes", "ready"), ("gone", "ready")]);
    let asked = look(&mut bed);
    assert_eq!(names(&asked), ["notes", "gone", "all"]);
    let connected = entry("notes", "connected");
    answer(&mut bed, &asked[0], &[&connected]);
    answer(&mut bed, &asked[1], &[&entry("gone", "connected")]);
    told_why(&mut bed, "notes", "failed", Some("it broke"));

    // The settings have another one by now, which this conversation does not, and one less.
    let mut fresh = entry("fresh", "connected");
    fresh["runtimeStatus"] = Value::Null;
    answer(&mut bed, &asked[2], &[&connected, &fresh]);
    assert_eq!(shown(&bed), ["notes failed: it broke", "gone connected 2"]);
    let asked = questions(&mut bed);
    assert_eq!(names(&asked), ["notes", "fresh", "gone"]);
    answer(&mut bed, &asked[0], &[&entry("notes", "failed")]);
    answer(&mut bed, &asked[1], &[]);
    answer(&mut bed, &asked[2], &[]);
    assert_eq!(shown(&bed), ["notes failed: it broke"]);
    assert_eq!(look(&mut bed), []);
}

#[test]
fn servers_another_conversation_had_loaded_anew_are_asked_for_again() {
    let mut bed = with(&[("notes", "ready"), ("dies", "failed")]);
    let asked = look(&mut bed);
    let (notes, dies) = (entry("notes", "connected"), entry("dies", "failed"));
    answer(&mut bed, &asked[0], &[&notes]);
    answer(&mut bed, &asked[1], &[&dies]);
    answer(&mut bed, &asked[2], &[&notes, &dies]);
    bed.wait(4_000);
    assert_eq!(look(&mut bed), []);

    // Only those that go on are told.
    told(&mut bed, "notes", "ready");
    bed.wait(10_000);
    let asked = look(&mut bed);
    assert_eq!(names(&asked), ["notes", "all"]);
    answer(&mut bed, &asked[0], &[&notes]);
    answer(&mut bed, &asked[1], &[&notes]);
    let dies = only(questions(&mut bed), "dies");
    answer(&mut bed, &dies, &[]);
    assert_eq!(shown(&bed), ["notes connected 2"]);
}

#[test]
fn a_server_is_connected_again_once_it_says_so() {
    let mut bed = with(&[("notes", "ready"), ("dies", "failed")]);
    let key = reconnect(&mut bed, "dies");
    assert!(questions(&mut bed).is_empty(), "nothing of it is new yet");
    assert_eq!(bed.answer(RELOAD, json!({})), json!({}));
    let asked = only(questions(&mut bed), "dies");
    told(&mut bed, "notes", "ready");
    told(&mut bed, "dies", "starting");
    assert_eq!(bed.outcome(&key), None);
    assert_eq!(shown(&bed), ["notes connected", "dies pending"]);
    told(&mut bed, "dies", "ready");
    assert_eq!(bed.outcome(&key), DONE);
    answer(&mut bed, &asked, &[&entry("dies", "connected")]);
    assert_eq!(shown(&bed), ["notes connected", "dies connected 2"]);
    bed.wait(600_000);
    assert_eq!(bed.outcome(&key), DONE);
}

#[test]
fn each_server_says_itself_whether_it_is_connected_again() {
    const REFUSED: &str = "failed to refresh MCP servers: url is not supported for stdio";
    let again = |refusal: Option<&str>, says: Value| {
        let mut bed = with(&[("notes", "failed")]);
        let key = reconnect(&mut bed, "notes");
        match refusal {
            Some(why) => bed.refuse(RELOAD, why),
            None => bed.answer(RELOAD, json!({})),
        };
        let asked = only(questions(&mut bed), "notes");
        assert_eq!(bed.outcome(&key), None);
        answer(&mut bed, &asked, &[&says]);
        bed.outcome(&key)
    };
    let mut broken = entry("notes", "failed");
    broken["toolsError"] = json!("connection closed");
    let locked = entry("notes", "authenticationRequired");
    // Another conversation's settings may be the ones that cannot be read.
    assert_eq!(again(Some(REFUSED), entry("notes", "connected")), DONE);
    let own_words = failed("connection closed");
    assert_eq!(again(None, broken.clone()), own_words);
    assert_eq!(again(Some(REFUSED), broken), own_words);
    assert_eq!(again(None, locked), failed(""));
    assert_eq!(
        again(Some(REFUSED), entry("notes", "failed")),
        failed(REFUSED)
    );
}

#[test]
fn one_the_conversation_does_not_have_is_not_connected_again() {
    let mut bed = with(&[("notes", "ready")]);
    let key = reconnect(&mut bed, "nobody");
    bed.answer(RELOAD, json!({}));
    let asked = only(questions(&mut bed), "nobody");
    answer(&mut bed, &asked, &[]);
    assert_eq!(bed.outcome(&key), failed(""));
    assert_eq!(shown(&bed), ["notes connected"]);
}

#[test]
fn all_that_need_it_are_connected_again() {
    let mut bed = with(&[("notes", "ready"), ("dies", "failed"), ("late", "failed")]);
    let key = reconnect(&mut bed, "all");
    bed.answer(RELOAD, json!({}));
    assert_eq!(names(&questions(&mut bed)), ["dies", "late"]);
    told(&mut bed, "late", "ready");
    assert_eq!(bed.outcome(&key), None);
    told_why(&mut bed, "dies", "failed", Some("no such program"));
    assert_eq!(bed.outcome(&key), failed("no such program"));

    let key = reconnect(&mut bed, "all");
    bed.answer(RELOAD, json!({}));
    assert_eq!(names(&questions(&mut bed)), ["dies"]);
    told(&mut bed, "dies", "ready");
    assert_eq!(bed.outcome(&key), DONE);

    // None needs it any more: only the official server's word counts.
    let key = reconnect(&mut bed, "all");
    bed.answer(RELOAD, json!({}));
    assert_eq!(bed.outcome(&key), DONE);
    let key = reconnect(&mut bed, "all");
    bed.refuse(RELOAD, "the settings cannot be read");
    assert_eq!(bed.outcome(&key), failed("the settings cannot be read"));
    assert!(questions(&mut bed).is_empty());
}

#[test]
fn a_turn_may_hold_a_reconnect_back_for_longer_than_anybody_waits() {
    let mut bed = with(&[("dies", "failed")]);
    bed.runs("hello", TURN);
    let key = reconnect(&mut bed, "dies");
    bed.wait(59_999);
    assert_eq!(bed.outcome(&key), None);
    bed.wait(1);
    let unconfirmed = (DesktopOutcomeResult::Unconfirmed, String::new());
    assert_eq!(bed.outcome(&key), Some(unconfirmed.clone()));

    bed.wait(600_000);
    bed.turn_ended(MAIN, TURN, "completed");
    bed.answer(RELOAD, json!({}));
    let asked = only(questions(&mut bed), "dies");
    assert_eq!(bed.outcome(&key), Some(unconfirmed));
    answer(&mut bed, &asked, &[&entry("dies", "connected")]);
    assert_eq!(bed.outcome(&key), DONE);
    assert_eq!(shown(&bed), ["dies connected 2"]);
}

#[test]
fn how_a_server_stood_before_says_nothing_of_the_reconnect() {
    let mut bed = with(&[("dies", "failed"), ("late", "failed")]);
    let asked = look(&mut bed);
    let before = &asked[0];
    assert_eq!(names(&asked), ["dies", "late", "all"]);
    let first = reconnect(&mut bed, "dies");
    told(&mut bed, "dies", "failed");
    bed.answer(RELOAD, json!({}));
    let after = only(questions(&mut bed), "dies");
    answer(&mut bed, before, &[&entry("dies", "failed")]);
    // Nor is a list from then the last word.
    answer(
        &mut bed,
        &asked[2],
        &[&entry("dies", "failed"), &entry("late", "failed")],
    );
    assert_eq!(bed.outcome(&first), None);

    // The next one does not take it from the first.
    let second = reconnect(&mut bed, "late");
    bed.answer(RELOAD, json!({}));
    let late = only(questions(&mut bed), "late");
    answer(&mut bed, &after, &[&entry("dies", "connected")]);
    assert_eq!((bed.outcome(&first), bed.outcome(&second)), (DONE, None));
    answer(&mut bed, &late, &[&entry("late", "connected")]);
    assert_eq!(bed.outcome(&second), DONE);
    assert!(names(&look(&mut bed)).contains(&"all"));
}

#[test]
fn a_connection_that_is_lost_ends_the_wait_and_the_next_one_asks_again() {
    let mut bed = with(&[("notes", "ready"), ("dies", "failed")]);
    let asked = look(&mut bed);
    let entries = [entry("notes", "connected"), entry("dies", "failed")];
    answer(&mut bed, &asked[2], &entries.each_ref());
    let key = reconnect(&mut bed, "dies");
    bed.come_back("idle", json!([]));
    assert_eq!(bed.outcome(&key), failed(""));
    assert_eq!(shown(&bed), ["notes connected", "dies failed"]);
    assert_eq!(names(&look(&mut bed)), ["notes", "dies", "all"]);

    let key = reconnect(&mut bed, "dies");
    bed.fact(CodexFact::RelayExited);
    assert_eq!(bed.outcome(&key), failed(""));
}
