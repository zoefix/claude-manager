//! What a viewer sends is parsed strictly: anything unknown or out of bounds is refused.

mod common;

use cm_chat_proto::{
    AddChatImage, Capability, ChatAction, ChatCommand, ChatHello, ChatImageQuery, ChatItemsQuery,
    ChatListQuery, CloseChat, ItemTextQuery, MarkChatSeen, OpenChat, PermissionModeId, Provider,
    RequestError, StartChat, ViewerRequest, limits, parse_request,
};
use common::{INSTANCE, SESSION, chat_json};
use serde_json::{Value, json};

fn parse<T: ViewerRequest>(value: &Value) -> Result<T, RequestError> {
    parse_request(&value.to_string())
}

fn command(action: Value) -> Value {
    json!({ "chat": chat_json(), "key": "k-1", "action": action })
}

fn refused(value: Value) -> RequestError {
    match parse::<ChatCommand>(&value) {
        Ok(command) => panic!("took {command:?} from {value}"),
        Err(error) => error,
    }
}

#[test]
fn takes_each_sound_action() {
    for action in [
        json!({ "kind": "send", "text": "run the tests", "images": ["img-1"], "when": "now" }),
        json!({ "kind": "send", "text": "and in French", "when": "nextStep" }),
        json!({ "kind": "stop" }),
        json!({ "kind": "answer", "card": "request-7", "answer": { "kind": "permission", "decision": "allow", "option": 1 } }),
        json!({ "kind": "answer", "card": "q", "answer": { "kind": "question", "answers": [{ "labels": ["A"] }, { "other": "mine" }] } }),
        json!({ "kind": "answer", "card": "p", "answer": { "kind": "plan", "decision": { "kind": "approve", "then": "auto" } } }),
        json!({ "kind": "answer", "card": "p", "answer": { "kind": "plan", "decision": { "kind": "keepPlanning", "note": "more" } } }),
        json!({ "kind": "answer", "card": "s", "answer": { "kind": "subSession", "isStarted": false } }),
        json!({ "kind": "answer", "card": "t", "answer": { "kind": "terminal" } }),
        json!({ "kind": "setMode", "mode": "bypass", "confirmDangerous": true }),
        json!({ "kind": "setModel", "model": "claude-opus-5-5[1m]" }),
        json!({ "kind": "setEffort", "level": "max" }),
        json!({ "kind": "unqueue", "entry": "q1", "isBackToBox": true }),
        json!({ "kind": "retry" }),
    ] {
        let parsed = parse::<ChatCommand>(&command(action.clone()));
        assert!(parsed.is_ok(), "{action}: {parsed:?}");
    }
}

#[test]
fn refuses_a_field_it_does_not_know_at_any_depth() {
    let mut top = command(json!({ "kind": "stop" }));
    top["priority"] = json!(1);
    let mut in_chat = command(json!({ "kind": "stop" }));
    in_chat["chat"]["computer"] = json!("c");
    for value in [
        top,
        in_chat,
        command(json!({ "kind": "stop", "force": true })),
        command(json!({ "kind": "retry", "entry": "q1" })),
        command(json!({ "kind": "send", "text": "x", "silent": true })),
        command(
            json!({ "kind": "answer", "card": "c", "answer": { "kind": "permission", "decision": "allow", "scope": "repo" } }),
        ),
        command(
            json!({ "kind": "answer", "card": "c", "answer": { "kind": "question", "answers": [{ "labels": ["A"], "weight": 2 }] } }),
        ),
        command(
            json!({ "kind": "answer", "card": "c", "answer": { "kind": "plan", "decision": { "kind": "approve", "then": "auto", "x": 1 } } }),
        ),
        command(
            json!({ "kind": "answer", "card": "c", "answer": { "kind": "terminal", "now": true } }),
        ),
    ] {
        assert!(matches!(refused(value), RequestError::Malformed(_)));
    }
}

#[test]
fn refuses_kinds_and_values_it_does_not_know() {
    for value in [
        command(json!({ "kind": "rewind", "to": "x" })),
        command(
            json!({ "kind": "answer", "card": "c", "answer": { "kind": "vote", "choice": 1 } }),
        ),
        command(
            json!({ "kind": "answer", "card": "c", "answer": { "kind": "plan", "decision": { "kind": "later" } } }),
        ),
        command(json!({ "kind": "send", "text": "x", "when": "tomorrow" })),
    ] {
        assert!(matches!(refused(value), RequestError::Malformed(_)));
    }
    let unknown_mode = refused(command(json!({ "kind": "setMode", "mode": "turbo" })));
    assert!(matches!(unknown_mode, RequestError::Unsupported("mode")));
    assert_eq!(unknown_mode.reason(), Some("unsupported"));
    let unknown_decision = refused(command(
        json!({ "kind": "answer", "card": "c", "answer": { "kind": "permission", "decision": "allowForever" } }),
    ));
    assert!(matches!(unknown_decision, RequestError::Unsupported(_)));
}

#[test]
fn checks_keys_sessions_and_characters() {
    let mut bad_key = command(json!({ "kind": "stop" }));
    bad_key["key"] = json!("k 1");
    assert!(matches!(refused(bad_key), RequestError::Invalid("key")));
    let mut long_key = command(json!({ "kind": "stop" }));
    long_key["key"] = json!("k".repeat(65));
    assert!(matches!(refused(long_key), RequestError::Invalid("key")));
    let mut upper = command(json!({ "kind": "stop" }));
    upper["chat"]["session"] = json!("ABCDEF01-2345-6789-ABCD-EF0123456789");
    let mut path = command(json!({ "kind": "stop" }));
    path["chat"]["session"] = json!(format!("../{SESSION}"));
    assert!(matches!(
        refused(path),
        RequestError::Invalid("chat.session")
    ));
    assert!(matches!(
        refused(upper),
        RequestError::Invalid("chat.session")
    ));
    let escape = refused(command(json!({ "kind": "send", "text": "ls\u{1b}[2J" })));
    assert!(matches!(escape, RequestError::ControlCharacter("text")));
    let enter = refused(command(json!({ "kind": "send", "text": "a\rb" })));
    assert!(matches!(enter, RequestError::ControlCharacter("text")));
    let lines = parse::<ChatCommand>(&command(json!({ "kind": "send", "text": "a\n\tb" })));
    assert!(lines.is_ok());
}

#[test]
fn checks_lengths_counts_and_full_access() {
    let long = "x".repeat(limits::MAX_SEND_CHARS + 1);
    assert!(matches!(
        refused(command(json!({ "kind": "send", "text": long }))),
        RequestError::TooLong { field: "text", .. }
    ));
    let images: Vec<String> = (0..6).map(|index| format!("img-{index}")).collect();
    assert!(matches!(
        refused(command(
            json!({ "kind": "send", "text": "x", "images": images })
        )),
        RequestError::TooLong {
            field: "images",
            ..
        }
    ));
    assert!(matches!(
        refused(command(json!({ "kind": "send", "text": "  " }))),
        RequestError::Invalid("text")
    ));
    assert!(matches!(
        refused(command(json!({ "kind": "setMode", "mode": "bypass" }))),
        RequestError::Unconfirmed
    ));
    let note = "n".repeat(limits::MAX_NOTE_CHARS + 1);
    assert!(matches!(
        refused(command(
            json!({ "kind": "answer", "card": "c", "answer": { "kind": "permission", "decision": "deny", "note": note } })
        )),
        RequestError::TooLong { .. }
    ));
    assert!(matches!(
        refused(command(
            json!({ "kind": "answer", "card": "c", "answer": { "kind": "permission", "decision": "deny", "option": 0 } })
        )),
        RequestError::Invalid("answer.option")
    ));
    assert!(matches!(
        refused(command(
            json!({ "kind": "answer", "card": "c", "answer": { "kind": "plan", "decision": { "kind": "approve", "then": "bypass" } } })
        )),
        RequestError::Unconfirmed
    ));
    assert!(matches!(
        refused(command(
            json!({ "kind": "answer", "card": "c", "answer": { "kind": "question", "answers": [] } })
        )),
        RequestError::Invalid("answer.answers")
    ));
    for model in ["-p", "opus;rm", "", &"m".repeat(101)] {
        assert!(matches!(
            refused(command(json!({ "kind": "setModel", "model": model }))),
            RequestError::Invalid("model")
        ));
    }
    for level in ["MAX", "", "-x", "2x", "a b", &"x".repeat(21)] {
        assert!(matches!(
            refused(command(json!({ "kind": "setEffort", "level": level }))),
            RequestError::Invalid("effort")
        ));
    }
}

/// What a later Claude Code may call its levels and models.
#[test]
fn takes_the_names_of_a_later_day() {
    for level in ["max", "ultra", "extra-high", "max2"] {
        command_of(json!({ "kind": "setEffort", "level": level }));
        let start = json!({ "instance": INSTANCE, "folder": "/w", "key": "k", "text": "hi",
                            "effort": level });
        parse::<StartChat>(&start).expect("a sound start");
    }
    for model in [
        "opus",
        "claude-opus-6[1m]",
        "us.anthropic.claude-opus-4-1-20250805-v1:0",
    ] {
        command_of(json!({ "kind": "setModel", "model": model }));
    }
}

fn command_of(action: Value) -> ChatCommand {
    parse(&command(action)).expect("a sound command")
}

#[test]
fn keeps_to_what_the_viewer_was_given() {
    let phone = Capability::V1;
    let slash = command_of(json!({ "kind": "send", "text": "  /clear" }));
    assert!(matches!(
        slash.check_rights(phone),
        Err(RequestError::SlashCommand)
    ));
    let desktop: Vec<Capability> = [Capability::V1, Capability::DESKTOP].concat();
    assert!(slash.check_rights(&desktop).is_ok());
    for text in ["/", "/ clear", "\u{feff}/clear", "/clear\n/tmp/notes.txt"] {
        let slash = command_of(json!({ "kind": "send", "text": text }));
        assert!(
            matches!(slash.check_rights(phone), Err(RequestError::SlashCommand)),
            "{text:?}"
        );
    }
    // A path opens with a slash too, and is words.
    for text in ["/tmp/notes.txt what is this?", " /tmp/notes.txt"] {
        let words = command_of(json!({ "kind": "send", "text": text }));
        assert!(words.check_rights(phone).is_ok(), "{text:?}");
    }
    let photo = command_of(json!({ "kind": "send", "text": "", "images": ["img-1"] }));
    assert!(photo.check_rights(phone).is_ok());
    assert!(matches!(
        photo.check_rights(&[]),
        Err(RequestError::Unsupported("images"))
    ));
    let terminal =
        command_of(json!({ "kind": "answer", "card": "c", "answer": { "kind": "terminal" } }));
    assert!(matches!(
        terminal.check_rights(phone),
        Err(RequestError::Unsupported("terminal"))
    ));
    let bypass =
        command_of(json!({ "kind": "setMode", "mode": "bypass", "confirmDangerous": true }));
    assert!(bypass.check_rights(phone).is_ok());
    assert!(matches!(
        bypass.check_rights(&[]),
        Err(RequestError::Unsupported("fullAccess"))
    ));
    assert!(matches!(
        command_of(json!({ "kind": "stop" })).action,
        ChatAction::Stop
    ));
    let retry = command_of(json!({ "kind": "retry" }));
    assert!(retry.check_rights(&desktop).is_ok());
    assert!(matches!(
        retry.check_rights(phone),
        Err(RequestError::Unsupported("retry"))
    ));
}

#[test]
fn checks_the_other_requests() {
    let start = json!({ "instance": INSTANCE, "folder": "/w", "key": "s-1", "text": "go", "worktree": "fix-1" });
    assert!(parse::<StartChat>(&start).is_ok());
    let mut extra = start.clone();
    extra["sandbox"] = json!(true);
    assert!(parse::<StartChat>(&extra).is_err());
    let mut bypass = start.clone();
    bypass["mode"] = json!("bypass");
    assert!(matches!(
        parse::<StartChat>(&bypass),
        Err(RequestError::Unconfirmed)
    ));
    let mut flag = start;
    flag["worktree"] = json!("--force");
    assert!(matches!(
        parse::<StartChat>(&flag),
        Err(RequestError::Invalid("worktree"))
    ));

    assert!(
        parse::<AddChatImage>(&json!({ "instance": INSTANCE, "data": "iVBORw0KGgo=" })).is_ok()
    );
    for data in ["", "not base64!", "abc==="] {
        let image = json!({ "instance": INSTANCE, "data": data });
        assert!(parse::<AddChatImage>(&image).is_err(), "{data}");
    }

    assert!(parse::<OpenChat>(&json!({ "chat": chat_json(), "after": 3 })).is_ok());
    assert!(parse::<OpenChat>(&json!({ "chat": chat_json(), "since": 3 })).is_err());
    let mut wider = chat_json();
    wider["computer"] = json!("c");
    assert!(parse::<OpenChat>(&json!({ "chat": wider })).is_err());
    assert!(parse::<CloseChat>(&json!({ "chat": chat_json() })).is_ok());

    assert!(parse::<ChatListQuery>(&json!({})).is_ok());
    assert!(parse::<ChatListQuery>(&json!({ "limit": 201 })).is_err());
    assert!(parse::<ChatListQuery>(&json!({ "limit": 0 })).is_err());
    assert!(parse::<ChatItemsQuery>(&json!({ "chat": chat_json(), "cursor": "c" })).is_ok());
    assert!(parse::<ChatItemsQuery>(&json!({ "chat": chat_json(), "cursor": "" })).is_err());
    assert!(parse::<ItemTextQuery>(&json!({ "chat": chat_json(), "item": "a\nb" })).is_err());
    assert!(
        parse::<ChatImageQuery>(&json!({ "chat": chat_json(), "image": "img-1", "offset": 5 }))
            .is_ok()
    );
}

#[test]
fn takes_a_hello_from_any_version() {
    let hello: ChatHello =
        parse(&json!({ "protocol": 7, "capabilities": ["images", "holograms"], "device": "x" }))
            .expect("a hello always reads");
    assert_eq!(hello.protocol, 7);
    assert_eq!(
        hello.capabilities,
        [Capability::Images, Capability::Unknown]
    );
}

#[test]
fn refuses_what_is_not_json() {
    assert!(matches!(
        parse_request::<ChatCommand>("{\"chat\":"),
        Err(RequestError::Malformed(_))
    ));
    assert!(parse_request::<ChatCommand>("[]").is_err());
}

fn start(extra: Value) -> Value {
    let mut start = json!({ "instance": INSTANCE, "folder": "/w", "key": "s-1", "text": "go" });
    if let (Some(start), Some(extra)) = (start.as_object_mut(), extra.as_object()) {
        start.extend(extra.clone());
    }
    start
}

fn desktop() -> Vec<Capability> {
    [Capability::V1, Capability::DESKTOP].concat()
}

#[test]
fn takes_the_window_a_command_comes_from_only_from_the_desktop() {
    let mut value = command(json!({ "kind": "stop" }));
    value["viewer"] = json!("w1:tab");
    let from_window: ChatCommand = parse(&value).expect("a sound command");
    assert_eq!(from_window.viewer.as_deref(), Some("w1:tab"));
    assert!(matches!(
        from_window.check_rights(Capability::V1),
        Err(RequestError::Unsupported("viewer"))
    ));
    assert!(from_window.check_rights(&desktop()).is_ok());
    value["viewer"] = json!("w1\ntab");
    assert!(matches!(
        refused(value),
        RequestError::ControlCharacter("viewer")
    ));
}

#[test]
fn lets_only_a_desktop_tab_start_without_a_first_message() {
    let tab = start(json!({ "text": "", "host": "h1", "size": { "cols": 500, "rows": 40 } }));
    let parsed: StartChat = parse(&tab).expect("a tab may wait for its first message");
    assert!(matches!(
        parsed.check_rights(Capability::V1),
        Err(RequestError::Unsupported("host"))
    ));
    assert!(parsed.check_rights(&desktop()).is_ok());
    assert!(matches!(
        parse::<StartChat>(&start(json!({ "text": "" }))),
        Err(RequestError::Invalid("text"))
    ));
    let resumed: StartChat = parse(&start(
        json!({ "host": "h1", "resume": { "session": SESSION, "isFork": false } }),
    ))
    .expect("takes up a session");
    assert!(resumed.resume.is_some());
    let without_text: StartChat =
        parse(&json!({ "instance": INSTANCE, "folder": "/w", "key": "s-1", "host": "h1" }))
            .expect("text may be left out for a tab");
    assert_eq!(without_text.text, "");
}

#[test]
fn takes_a_conversation_over_only_from_who_was_told_it_may() {
    let over: StartChat = parse(&start(json!({
        "host": "h1", "resume": { "session": SESSION, "takeOver": true },
    })))
    .expect("the person's own choice");
    let mut earlier = desktop();
    earlier.retain(|capability| *capability != Capability::TakeOver);
    assert!(matches!(
        over.check_rights(&earlier),
        Err(RequestError::Unsupported("takeOver"))
    ));
    assert!(over.check_rights(&desktop()).is_ok());
    let resumed: StartChat = parse(&start(
        json!({ "host": "h1", "resume": { "session": SESSION } }),
    ))
    .expect("nobody chose anything");
    assert!(resumed.check_rights(&earlier).is_ok());
}

#[test]
fn has_a_conversation_back_only_for_who_knows_of_codex() {
    let back: StartChat = parse(&start(json!({
        "host": "h1", "resume": { "session": SESSION, "unarchive": true },
    })))
    .expect("the person's own choice");
    let without = desktop();
    assert!(!without.contains(&Capability::Codex));
    assert!(matches!(
        back.check_rights(&without),
        Err(RequestError::Unsupported("unarchive"))
    ));
    assert!(
        back.check_rights(&[without, vec![Capability::Codex]].concat())
            .is_ok()
    );
}

#[test]
fn starts_with_codex_only_for_who_was_told_it_may() {
    let codex: StartChat = parse(&start(json!({ "provider": "codex" }))).expect("a known one");
    assert_eq!(codex.provider, Some(Provider::Codex));
    assert!(matches!(
        codex.check_rights(&desktop()),
        Err(RequestError::Unsupported("provider"))
    ));
    let told = [desktop(), vec![Capability::Codex]].concat();
    assert!(codex.check_rights(&told).is_ok());
    // Claude is what every viewer starts with.
    let claude: StartChat = parse(&start(json!({ "provider": "claude" }))).expect("a known one");
    assert!(claude.check_rights(Capability::V1).is_ok());
    assert!(matches!(
        parse::<StartChat>(&start(json!({ "provider": "later" }))),
        Err(RequestError::Unsupported("provider"))
    ));
}

#[test]
fn checks_what_a_tab_names() {
    for (extra, field) in [
        (json!({ "resume": { "session": "../x" } }), "resume.session"),
        (json!({ "parent": "not-a-session" }), "parent"),
        (json!({ "size": { "cols": 0, "rows": 40 } }), "size"),
        (json!({ "host": "" }), "host"),
    ] {
        let error = parse::<StartChat>(&start(extra.clone())).expect_err("refused");
        assert!(
            matches!(error, RequestError::Invalid(name) if name == field),
            "{extra}: {error:?}"
        );
    }
    for extra in [
        json!({ "resume": { "session": SESSION, "at": "x" } }),
        json!({ "size": { "cols": 80, "rows": 24, "dpi": 2 } }),
        json!({ "size": { "cols": -1, "rows": 24 } }),
    ] {
        assert!(
            matches!(
                parse::<StartChat>(&start(extra.clone())),
                Err(RequestError::Malformed(_))
            ),
            "{extra}"
        );
    }
}

#[test]
fn takes_full_access_at_the_start_only_confirmed_and_from_a_viewer_given_it() {
    assert!(matches!(
        parse::<StartChat>(&start(json!({ "mode": "bypass" }))),
        Err(RequestError::Unconfirmed)
    ));
    assert!(matches!(
        parse::<StartChat>(&start(
            json!({ "mode": "bypass", "confirmDangerous": false })
        )),
        Err(RequestError::Unconfirmed)
    ));
    let confirmed: StartChat = parse(&start(
        json!({ "mode": "bypass", "confirmDangerous": true }),
    ))
    .expect("confirmed");
    assert!(confirmed.check_rights(Capability::V1).is_ok());
    let without = [Capability::Images, Capability::Queue, Capability::PlanModes];
    assert!(matches!(
        confirmed.check_rights(&without),
        Err(RequestError::Unsupported("fullAccess"))
    ));
    let calm: StartChat = parse(&start(json!({ "mode": "plan", "confirmDangerous": true })))
        .expect("a confirmation nothing needs is harmless");
    assert!(calm.check_rights(&without).is_ok());
    assert!(matches!(
        parse::<StartChat>(&start(json!({ "mode": "turbo", "confirmDangerous": true }))),
        Err(RequestError::Unsupported("mode"))
    ));
}

/// Claude Code's settings or a launch start a session in it; from another mode no key leads there.
#[test]
fn takes_dont_ask_at_the_start_and_never_as_a_mode_to_go_over_to() {
    let started: StartChat = parse(&start(json!({ "mode": "dontAsk" }))).expect("a start in it");
    assert_eq!(started.mode, Some(PermissionModeId::DontAsk));
    assert!(started.check_rights(&[]).is_ok());
    assert!(matches!(
        refused(command(json!({ "kind": "setMode", "mode": "dontAsk" }))),
        RequestError::Unsupported("mode")
    ));
    let approve = json!({ "kind": "plan", "decision": { "kind": "approve", "then": "dontAsk" } });
    assert!(matches!(
        refused(command(
            json!({ "kind": "answer", "card": "c", "answer": approve })
        )),
        RequestError::Unsupported("answer.then")
    ));
}

#[test]
fn checks_how_a_tab_starts_in_a_worktree() {
    let tab = |worktree: Value| start(json!({ "host": "h1", "worktreeStart": worktree }));
    for worktree in [
        json!({}),
        json!({ "base": "head", "setsBase": true }),
        json!({ "base": "fresh" }),
        json!({ "name": "fix-1", "isExisting": true }),
        json!({ "name": "fix-1", "base": "fresh", "setsBase": true }),
    ] {
        let parsed: StartChat = parse(&tab(worktree.clone())).expect("a sound worktree");
        assert!(matches!(
            parsed.check_rights(Capability::V1),
            Err(RequestError::Unsupported("host"))
        ));
        assert!(parsed.check_rights(&desktop()).is_ok(), "{worktree}");
    }
    for (worktree, field) in [
        (json!({ "name": "--force" }), "worktreeStart.name"),
        (json!({ "name": "" }), "worktreeStart.name"),
        (json!({ "isExisting": true }), "worktreeStart.isExisting"),
        (json!({ "setsBase": true }), "worktreeStart.setsBase"),
    ] {
        let error = parse::<StartChat>(&tab(worktree.clone())).expect_err("refused");
        assert!(
            matches!(error, RequestError::Invalid(name) if name == field),
            "{worktree}: {error:?}"
        );
    }
    assert!(matches!(
        parse::<StartChat>(&tab(json!({ "base": "main", "setsBase": true }))),
        Err(RequestError::Unsupported("worktreeStart.base"))
    ));
    assert!(matches!(
        parse::<StartChat>(&tab(json!({ "name": "fix-1", "branch": "x" }))),
        Err(RequestError::Malformed(_))
    ));
    let both = start(json!({ "host": "h1", "worktree": "fix-1", "worktreeStart": {} }));
    assert!(matches!(
        parse::<StartChat>(&both),
        Err(RequestError::Invalid("worktreeStart"))
    ));
}

fn image(extra: Value) -> Value {
    let mut image = json!({ "instance": INSTANCE, "data": "iVBORw0KGgo=" });
    if let (Some(image), Some(extra)) = (image.as_object_mut(), extra.as_object()) {
        image.extend(extra.clone());
    }
    image
}

#[test]
fn takes_an_image_in_parts_that_fit_together() {
    let first: AddChatImage =
        parse(&image(json!({ "offset": 0, "total": 300_000 }))).expect("a first part");
    assert!(first.is_part());
    assert!(matches!(
        first.check_rights(Capability::V1),
        Err(RequestError::Unsupported("imageParts"))
    ));
    let granted = [Capability::Images, Capability::ImageParts];
    assert!(first.check_rights(&granted).is_ok());
    assert!(
        parse::<AddChatImage>(&image(
            json!({ "upload": "img-2", "offset": 8, "total": 16 })
        ))
        .is_ok()
    );
    let whole: AddChatImage = parse(&image(json!({}))).expect("a whole image");
    assert!(!whole.is_part());
    assert!(matches!(
        whole.check_rights(&[]),
        Err(RequestError::Unsupported("images"))
    ));
    for (extra, field) in [
        (json!({ "total": 16 }), "offset"),
        (json!({ "offset": 0 }), "total"),
        (json!({ "offset": 0, "total": 0 }), "total"),
        (
            json!({ "upload": "img-2", "offset": 0, "total": 16 }),
            "upload",
        ),
        (json!({ "offset": 8, "total": 16 }), "upload"),
        (
            json!({ "upload": "img 2", "offset": 8, "total": 16 }),
            "upload",
        ),
        (
            json!({ "upload": "img-2", "offset": 12, "total": 16 }),
            "data",
        ),
    ] {
        let error = parse::<AddChatImage>(&image(extra.clone())).expect_err("refused");
        assert!(
            matches!(error, RequestError::Invalid(name) if name == field),
            "{extra}: {error:?}"
        );
    }
    let too_big = image(json!({ "offset": 0, "total": limits::MAX_IMAGE_BYTES + 1 }));
    assert!(matches!(
        parse::<AddChatImage>(&too_big),
        Err(RequestError::TooLong { field: "total", .. })
    ));
}

#[test]
fn holds_each_part_to_its_own_limit() {
    let largest = "A".repeat(limits::base64_len(limits::MAX_IMAGE_PART_BYTES));
    let total = limits::MAX_IMAGE_BYTES;
    let fits = json!({ "instance": INSTANCE, "data": largest, "offset": 0, "total": total });
    assert!(parse::<AddChatImage>(&fits).is_ok());
    let over = json!({ "instance": INSTANCE, "data": format!("{largest}AAAA"), "offset": 0, "total": total });
    assert!(matches!(
        parse::<AddChatImage>(&over),
        Err(RequestError::TooLong { field: "data", .. })
    ));
    let whole = json!({ "instance": INSTANCE, "data": format!("{largest}AAAA") });
    assert!(parse::<AddChatImage>(&whole).is_ok());
}

#[test]
fn marks_a_conversation_seen_strictly() {
    assert!(parse::<MarkChatSeen>(&json!({ "chat": chat_json() })).is_ok());
    assert!(parse::<MarkChatSeen>(&json!({ "chat": chat_json(), "all": true })).is_err());
    let mut wider = chat_json();
    wider["computer"] = json!("c");
    assert!(parse::<MarkChatSeen>(&json!({ "chat": wider })).is_err());
}
