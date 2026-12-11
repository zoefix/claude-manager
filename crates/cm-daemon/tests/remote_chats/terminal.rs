//! A conversation's terminal on a paired phone of the third contract version, the whole way
//! (`remote.md`, 第三期契約): the phone declares `chatTerminal`, the person at the computer lets it
//! use the terminal on top of full access, and the phone sees the screen the computer's pane
//! shows, presses keys by name and pastes whole text into the same `claude`, never taking the
//! pane from the window or resizing the terminal. Each switch going off ends its terminals at
//! once; so do the account stopping and the opening's time. A phone that did not declare it sees
//! none of it.

use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use cm_chat_screen::Screen;
use cm_client::HeldEvent;
use cm_proto::{PairedPhone, RemoteOutcome, UpdatePairedPhone, method};
use cm_remote::api::{ApiError, BusyReason, Missing, PhoneCapability};
use serde_json::{Value, json};

use crate::common::WAIT;
use crate::setup::{Computer, PhoneLink};
use crate::support::{NEXT, SESSION, contains, event, file_until};

const THIRD: &str = "2f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";
pub(crate) const DRAWN: &str = "? for shortcuts";

pub(crate) async fn set(
    computer: &Computer,
    phone: &PhoneLink,
    full_access: Option<bool>,
    terminal: Option<bool>,
) -> PairedPhone {
    computer
        .served
        .app
        .call::<method::RemotePhoneSet>(UpdatePairedPhone {
            phone: phone.id.clone(),
            name: None,
            can_send: None,
            can_answer: None,
            can_use_full_access: full_access,
            can_start_stop: None,
            can_use_terminal: terminal,
        })
        .await
        .unwrap()
}

/// The phone says it can use a conversation's terminal.
async fn declare(phone: &mut PhoneLink) -> Value {
    phone
        .call(
            "computer.get",
            json!({"chat": {"protocol": 1}, "features": ["chatTerminal"]}),
        )
        .await
        .unwrap()
}

/// A computer with a phone that may use the terminal and said it can, and a conversation of
/// the daemon's: the computer, the phone, the host and the conversation as JSON.
async fn ready() -> (Computer, PhoneLink, String, Value) {
    let mut computer = Computer::start().await;
    let mut phone = computer.pair().await;
    let paired = set(&computer, &phone, Some(true), Some(true)).await;
    assert!(paired.can_use_terminal && paired.can_use_full_access);
    let info = declare(&mut phone).await;
    assert_eq!(info["features"], json!(["chatTerminal"]), "{info}");
    let (host, chat) = started(&computer, SESSION, 1).await;
    (computer, phone, host, chat)
}

pub(crate) async fn started(computer: &Computer, session: &str, run: u32) -> (String, Value) {
    let resume = json!({"resume": {"session": session, "isFork": false}});
    let (host, started) = computer.served.start_chat(resume).await;
    computer.served.hello(&host, run, session).await;
    (host, serde_json::to_value(&started.chat).unwrap())
}

/// The phone's screen, made as the phone's core makes it from the stream.
pub(crate) struct Seen {
    pub(crate) subscription: u64,
    pub(crate) terminal: String,
    pub(crate) generation: u64,
    pub(crate) screen: Option<Screen>,
    parts: Vec<u8>,
    next_at: Option<u64>,
    /// Every output's bytes, for what the program printed and drew over at once.
    printed: Vec<u8>,
    /// Whole screens the phone made.
    screens: usize,
}

impl Seen {
    pub(crate) fn of(opened: &Value) -> Self {
        Self {
            subscription: opened["subscription"].as_u64().unwrap(),
            terminal: opened["terminal"].as_str().unwrap().to_owned(),
            generation: opened["generation"].as_u64().unwrap(),
            screen: None,
            parts: Vec::new(),
            next_at: None,
            printed: Vec::new(),
            screens: 0,
        }
    }

    pub(crate) fn apply(&mut self, event: &Value) {
        let data = || STANDARD.decode(event["data"].as_str().unwrap()).unwrap();
        match event["kind"].as_str().unwrap() {
            "screen" => {
                if event["part"] == 1 {
                    self.parts.clear();
                }
                self.parts.extend(data());
                if event["part"] == event["parts"] {
                    let size = |side: &str| u16::try_from(event[side].as_u64().unwrap()).unwrap();
                    let mut screen = Screen::new(size("cols"), size("rows")).unwrap();
                    screen.feed(&self.parts);
                    self.screen = Some(screen);
                    self.screens += 1;
                    self.generation = event["generation"].as_u64().unwrap();
                    self.next_at = None;
                }
            }
            "output" => {
                let bytes = data();
                let at = event["at"].as_u64().unwrap();
                assert!(self.next_at.is_none_or(|next| next == at), "a gap: {event}");
                self.next_at = Some(at + bytes.len() as u64);
                self.screen.as_mut().expect("a screen first").feed(&bytes);
                self.printed.extend_from_slice(&bytes);
            }
            "resize" => {
                let size = |side: &str| u16::try_from(event[side].as_u64().unwrap()).unwrap();
                let screen = self.screen.as_mut().unwrap();
                screen.resize(size("cols"), size("rows")).unwrap();
            }
            _ => {}
        }
    }

    pub(crate) fn text(&self) -> String {
        self.screen
            .as_ref()
            .map(|screen| screen.tail(100))
            .unwrap_or_default()
    }

    /// Follows the stream until the screen shows `wanted`.
    pub(crate) async fn until_shown(&mut self, phone: &mut PhoneLink, wanted: &str) {
        let deadline = tokio::time::Instant::now() + WAIT;
        while !self.text().contains(wanted) {
            assert!(
                tokio::time::Instant::now() < deadline,
                "never shown {wanted:?}: {}",
                self.text()
            );
            let event = phone.next_event(self.subscription).await;
            self.apply(&event);
        }
    }

    /// Follows the stream until it made a whole screen of a generation other than `old`.
    async fn until_generation_past(&mut self, phone: &mut PhoneLink, old: u64) {
        while self.screen.is_none() || self.generation == old {
            let event = phone.next_event(self.subscription).await;
            self.apply(&event);
        }
    }

    /// Follows the stream until the program printed `wanted`, whatever it drew over it since.
    async fn until_printed(&mut self, phone: &mut PhoneLink, wanted: &[u8]) {
        while !contains(&self.printed, wanted) {
            let event = phone.next_event(self.subscription).await;
            self.apply(&event);
        }
    }

    /// The stream's next event of `kind`, the ones before it applied.
    pub(crate) async fn until_kind(&mut self, phone: &mut PhoneLink, kind: &str) -> Value {
        loop {
            let event = phone.next_event(self.subscription).await;
            self.apply(&event);
            if event["kind"] == kind {
                return event;
            }
        }
    }
}

async fn open(phone: &mut PhoneLink, chat: &Value) -> Seen {
    let opened = phone
        .call("chatTerminal.open", json!({"chat": chat}))
        .await
        .unwrap();
    Seen::of(&opened)
}

pub(crate) fn keys(seen: &Seen, n: u64, keys: &[&str]) -> Value {
    json!({"terminal": seen.terminal, "generation": seen.generation, "n": n, "keys": keys})
}

pub(crate) async fn typed_until(computer: &Computer, run: u32, wanted: &[u8]) -> Vec<u8> {
    let input = computer.served.run.ctl_file(&format!("claude-{run}.input"));
    file_until(&input, |bytes| contains(bytes, wanted)).await
}

pub(crate) fn typed(computer: &Computer, run: u32) -> Vec<u8> {
    let input = computer.served.run.ctl_file(&format!("claude-{run}.input"));
    std::fs::read(input).unwrap_or_default()
}

async fn activity(computer: &Computer, phone: &PhoneLink) -> Vec<cm_proto::RemoteActivity> {
    computer
        .served
        .app
        .call::<method::RemoteActivityList>(cm_proto::RemoteActivityQuery {
            phone: phone.id.clone(),
            limit: None,
        })
        .await
        .unwrap()
}

pub(crate) async fn host_view(computer: &Computer, host: &str) -> cm_proto::ChatHost {
    computer
        .served
        .run
        .hosts()
        .await
        .into_iter()
        .find(|listed| listed.id == host)
        .unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_phone_given_the_terminal_sees_it_presses_keys_and_pastes_whole_text() {
    let (computer, mut phone, host, chat) = ready().await;
    let run = &computer.served.run;
    let mut pane = run.terminal(&host).await;
    let size = run.size_of(&host).await;

    let mut seen = open(&mut phone, &chat).await;
    assert!(seen.generation > 0);
    seen.until_shown(&mut phone, DRAWN).await;
    let listed = host_view(&computer, &host).await;
    assert_eq!(listed.phone_terminals.len(), 1);
    assert_eq!(listed.phone_terminals[0].phone, phone.id);

    // Until the program takes pastes bracketed, no text goes in: lines would run one by one.
    let early = json!({"terminal": seen.terminal, "generation": seen.generation, "key": "s0",
        "text": "rm -rf build\nls", "enter": true});
    assert_eq!(
        phone.call("chatTerminal.send", early).await,
        Err(ApiError::Busy {
            reason: BusyReason::NoPaste
        })
    );

    // What Claude Code prints reaches the phone as it comes.
    run.screen(1, "a", "\x1b[?2004h\r\nfrom the terminal\r\n");
    seen.until_shown(&mut phone, "from the terminal").await;

    // Keys by name, as the terminal's cursor key mode has them; again with the same `n`, never.
    phone
        .call(
            "chatTerminal.keys",
            keys(&seen, 1, &["backTab", "up", "interrupt"]),
        )
        .await
        .unwrap();
    typed_until(&computer, 1, b"\x1b[Z\x1b[A\x03").await;
    phone
        .call("chatTerminal.keys", keys(&seen, 1, &["one"]))
        .await
        .unwrap();
    run.screen(1, "b", "\x1b[?1hcursor keys\r\n");
    seen.until_shown(&mut phone, "cursor keys").await;
    phone
        .call("chatTerminal.keys", keys(&seen, 2, &["up", "enter"]))
        .await
        .unwrap();
    let input = typed_until(&computer, 1, b"\x1bOA\r").await;
    assert!(!contains(&input, b"1"), "the resent keys were not pressed");

    // Whole text, as one bracketed paste without control characters, then Enter; once a key.
    let send = json!({"terminal": seen.terminal, "generation": seen.generation, "key": "s1",
        "text": "!ls\u{7}\nnext\u{1b}[201~", "enter": true});
    phone.call("chatTerminal.send", send.clone()).await.unwrap();
    typed_until(&computer, 1, b"\x1b[200~!ls\nnext[201~\x1b[201~\r").await;
    phone.call("chatTerminal.send", send).await.unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    let pasted = typed(&computer, 1);
    assert_eq!(
        pasted
            .windows(6)
            .filter(|window| window == b"\x1b[200~")
            .count(),
        1,
        "the same key pastes once"
    );
    seen.until_printed(&mut phone, b"> !ls").await;

    // Keys meant for another `claude` press nothing.
    let stale = json!({"terminal": seen.terminal, "generation": seen.generation + 1,
        "n": 3, "keys": ["enter"]});
    assert_eq!(
        phone.call("chatTerminal.keys", stale).await,
        Err(ApiError::Busy {
            reason: BusyReason::TerminalChanged
        })
    );

    // A resync starts the stream over from a fresh screen.
    let watching = phone
        .call("chatTerminal.resync", json!({"terminal": seen.terminal}))
        .await
        .unwrap();
    assert_eq!(watching["subscription"].as_u64(), Some(seen.subscription));
    let first = loop {
        let event = phone.next_event(seen.subscription).await;
        if event["kind"] == "screen" || event["kind"] == "output" {
            break event;
        }
    };
    assert_eq!(first["kind"], "screen", "{first}");

    // The window names the phone that typed there just now.
    let listed = host_view(&computer, &host).await;
    assert!(listed.phone_terminals[0].typed_at.is_some());

    // The computer's window kept its pane and its size all along, and saw what the phone typed.
    let mut pane_text = Vec::new();
    while !contains(&pane_text, b"> !ls") {
        match tokio::time::timeout(WAIT, pane.next_event()).await.unwrap() {
            Some(HeldEvent::Stdout(bytes)) => pane_text.extend_from_slice(&bytes),
            Some(HeldEvent::Detached(reason)) => panic!("the pane was let go: {reason:?}"),
            Some(_) => {}
            None => panic!("the pane closed"),
        }
    }
    assert_eq!(run.size_of(&host).await, size);

    phone
        .call("chatTerminal.close", json!({"terminal": seen.terminal}))
        .await
        .unwrap();
    let deadline = tokio::time::Instant::now() + WAIT;
    loop {
        let recorded = activity(&computer, &phone).await;
        let done = |action: &str| {
            recorded.iter().find(|entry| {
                entry.outcome == RemoteOutcome::Succeeded
                    && serde_json::to_value(entry.action).unwrap() == action
            })
        };
        let has = |action: &str| done(action).is_some();
        let keys = done("terminalKeys").and_then(|entry| entry.amount);
        let send = done("terminalSend").and_then(|entry| entry.amount);
        let is_all = has("terminalOpen") && has("terminalClose") && has("terminalInterrupt");
        if is_all && keys == Some(5) && send == Some(1) {
            assert!(
                host_view(&computer, &host).await.phone_terminals.is_empty(),
                "the window no longer names the phone"
            );
            break;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "not all recorded: {recorded:?}"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    computer.served.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn turning_off_the_terminal_or_full_access_ends_the_phones_terminals_at_once() {
    let (computer, mut phone, _host, chat) = ready().await;
    let mut seen = open(&mut phone, &chat).await;
    seen.until_shown(&mut phone, DRAWN).await;
    let paired = set(&computer, &phone, None, Some(false)).await;
    assert!(!paired.can_use_terminal && paired.can_use_full_access);
    let ended = seen.until_kind(&mut phone, "ended").await;
    assert_eq!(ended["reason"], "switchOff");
    assert_eq!(
        phone
            .call("chatTerminal.keys", keys(&seen, 1, &["enter"]))
            .await,
        Err(ApiError::NotAllowed {
            capability: PhoneCapability::ChatTerminal
        })
    );

    set(&computer, &phone, None, Some(true)).await;
    let mut seen = open(&mut phone, &chat).await;
    seen.until_shown(&mut phone, DRAWN).await;
    let paired = set(&computer, &phone, Some(false), None).await;
    assert!(!paired.can_use_terminal, "it builds on full access");
    let ended = seen.until_kind(&mut phone, "ended").await;
    assert_eq!(ended["reason"], "switchOff");
    let info = declare(&mut phone).await;
    assert!(
        !info["capabilities"]
            .as_array()
            .unwrap()
            .contains(&json!("chatTerminal"))
    );
    assert_eq!(
        phone.call("chatTerminal.open", json!({"chat": chat})).await,
        Err(ApiError::NotAllowed {
            capability: PhoneCapability::FullAccess
        })
    );
    computer.served.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_phone_opens_two_terminals_at_most_and_presses_240_keys_a_minute() {
    let (computer, mut phone, _host, chat) = ready().await;
    let (_, second) = started(&computer, NEXT, 2).await;
    let (_, third) = started(&computer, THIRD, 3).await;
    let mut seen = open(&mut phone, &chat).await;
    seen.until_shown(&mut phone, DRAWN).await;
    open(&mut phone, &second).await;
    assert_eq!(
        phone
            .call("chatTerminal.open", json!({"chat": third}))
            .await,
        Err(ApiError::Busy {
            reason: BusyReason::Terminals
        })
    );
    let again = phone
        .call("chatTerminal.open", json!({"chat": chat}))
        .await
        .unwrap();
    assert_eq!(
        again["terminal"],
        seen.terminal.as_str(),
        "the same opening"
    );

    for n in 1..=15 {
        phone
            .call("chatTerminal.keys", keys(&seen, n, &["left"; 16]))
            .await
            .unwrap();
    }
    assert!(matches!(
        phone
            .call("chatTerminal.keys", keys(&seen, 16, &["left"]))
            .await,
        Err(ApiError::RateLimited { .. })
    ));
    computer.served.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_opening_ends_when_its_time_is_up_and_when_the_account_stops() {
    let (computer, mut phone, _host, chat) = ready().await;
    cm_daemon::testing::phone_terminals_last(computer.data(), Duration::from_secs(2)).unwrap();
    let mut seen = open(&mut phone, &chat).await;
    let ended = seen.until_kind(&mut phone, "ended").await;
    assert_eq!(ended["reason"], "timeUp");
    assert_eq!(
        phone
            .call("chatTerminal.keys", keys(&seen, 1, &["enter"]))
            .await,
        Err(ApiError::NotFound {
            what: Missing::Terminal
        })
    );

    cm_daemon::testing::phone_terminals_last(computer.data(), Duration::from_secs(600)).unwrap();
    let mut seen = open(&mut phone, &chat).await;
    seen.until_shown(&mut phone, DRAWN).await;
    computer
        .served
        .run
        .client
        .call::<method::InstanceStop>(cm_proto::StopInstance {
            instance: "Work".into(),
            force: false,
        })
        .await
        .unwrap();
    let ended = seen.until_kind(&mut phone, "ended").await;
    assert_eq!(ended["reason"], "accountStopped");
    computer.served.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_phone_with_the_terminal_hands_a_card_to_it() {
    let (computer, mut phone, host, chat) = ready().await;
    let opened = phone
        .call("chat.open", json!({"chat": chat}))
        .await
        .unwrap();
    let stream = opened["subscription"].as_u64().unwrap();
    computer.served.run.say(
        &host,
        &[
            event(json!({"kind": "turn_start", "turn": "t1", "session": SESSION})),
            json!({"type": "permission", "id": "p1", "kind": "permission", "tool": "Bash",
                "input": {"command": "pnpm test"}, "canRemember": false}),
        ],
    );
    let seen = phone
        .until(stream, |event| {
            event["kind"] == "itemAdded" && event["item"]["body"]["kind"] == "card"
        })
        .await;
    let card = seen.last().unwrap()["item"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let to_terminal = json!({"chat": chat, "key": "t1", "action": {"kind": "answer",
        "card": card, "answer": {"kind": "terminal"}}});
    phone.call("chat.command", to_terminal).await.unwrap();
    phone
        .until(stream, |event| event.to_string().contains("inTerminal"))
        .await;
    computer.served.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_phone_that_did_not_declare_the_terminal_hears_nothing_of_it() {
    let mut computer = Computer::start().await;
    let mut phone = computer.pair().await;
    let (_host, chat) = started(&computer, SESSION, 1).await;
    set(&computer, &phone, Some(true), None).await;
    let before = phone
        .call("computer.get", json!({"chat": {"protocol": 1}}))
        .await
        .unwrap();
    let paired = set(&computer, &phone, None, Some(true)).await;
    assert!(paired.can_use_terminal && !paired.has_terminal_app);
    let after = phone
        .call("computer.get", json!({"chat": {"protocol": 1}}))
        .await
        .unwrap();
    assert_eq!(after["capabilities"], before["capabilities"]);
    assert!(
        after
            .get("features")
            .is_none_or(|features| features == &json!([]))
    );
    assert!(!after.to_string().contains("\"chatTerminal\""), "{after}");
    let heard = phone.heard.join("\n");
    assert!(!heard.contains("\"chatTerminal\""), "{heard}");
    assert_eq!(
        phone.call("chatTerminal.open", json!({"chat": chat})).await,
        Err(ApiError::Unsupported {
            what: "chatTerminal".to_owned()
        })
    );
    let to_terminal = json!({"chat": chat, "key": "t1", "action": {"kind": "answer",
        "card": "c1", "answer": {"kind": "terminal"}}});
    assert_eq!(
        phone.call("chat.command", to_terminal).await,
        Err(ApiError::Unsupported {
            what: "terminal".to_owned()
        })
    );

    // Once it says it can, the switch shows and the settings know its app can use it.
    let info = declare(&mut phone).await;
    assert!(
        info["capabilities"]
            .as_array()
            .unwrap()
            .contains(&json!("chatTerminal"))
    );
    let deadline = tokio::time::Instant::now() + WAIT;
    loop {
        let status = computer
            .served
            .app
            .call::<method::RemoteStatusGet>(())
            .await
            .unwrap();
        if status.phones[0].has_terminal_app {
            break;
        }
        assert!(tokio::time::Instant::now() < deadline, "never known");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    computer.served.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_new_claude_starts_the_phones_screen_over_and_keys_for_the_old_one_press_nothing() {
    let (computer, mut phone, host, chat) = ready().await;
    let mut seen = open(&mut phone, &chat).await;
    seen.until_shown(&mut phone, DRAWN).await;
    let old = seen.generation;
    let full = json!({"chat": chat, "key": "p-bypass",
        "action": {"kind": "setMode", "mode": "bypass", "confirmDangerous": true}});
    phone.call("chat.command", full).await.unwrap();
    seen.until_kind(&mut phone, "relaunching").await;
    seen.until_generation_past(&mut phone, old).await;
    computer.served.hello(&host, 2, SESSION).await;
    let stale = json!({"terminal": seen.terminal, "generation": old, "n": 1, "keys": ["enter"]});
    assert_eq!(
        phone.call("chatTerminal.keys", stale).await,
        Err(ApiError::Busy {
            reason: BusyReason::TerminalChanged
        })
    );
    phone
        .call("chatTerminal.keys", keys(&seen, 1, &["backTab"]))
        .await
        .unwrap();
    typed_until(&computer, 2, b"\x1b[Z").await;
    assert!(
        !contains(&typed(&computer, 1), b"\x1b[Z"),
        "not the old one"
    );
    computer.served.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_flood_of_output_gives_way_to_fresh_screens() {
    let (computer, mut phone, _host, chat) = ready().await;
    let mut seen = open(&mut phone, &chat).await;
    seen.until_shown(&mut phone, DRAWN).await;
    let screens = seen.screens;
    computer.served.run.screen(1, "big.flood", "8");
    seen.until_shown(&mut phone, "FLOOD-DONE").await;
    assert!(
        seen.screens > screens,
        "fresh screens in place of what waited"
    );
    assert!(
        seen.printed.len() < 4 * 1024 * 1024,
        "far less than the flood: {}",
        seen.printed.len()
    );
    // It goes on as before.
    computer
        .served
        .run
        .screen(1, "after", "after the flood\r\n");
    seen.until_shown(&mut phone, "after the flood").await;
    computer.served.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_key_waits_while_the_computer_reads_the_screen_and_then_says_it_is_busy() {
    let mut computer = Computer::start().await;
    let mut phone = computer.pair().await;
    set(&computer, &phone, Some(true), Some(true)).await;
    declare(&mut phone).await;
    // The model dialog `/model` opens is drawn only once the test lets it.
    let hold = computer.served.run.ctl_file("claude-1.hold");
    std::fs::write(&hold, "").unwrap();
    let (host, started) = computer.served.start_chat(json!({})).await;
    computer.served.hello(&host, 1, SESSION).await;
    typed_until(&computer, 1, b"/model\x1b[201~\r").await;
    // Named by its `hello` now.
    let chat = json!({"instance": started.chat.instance, "session": SESSION});
    let mut seen = open(&mut phone, &chat).await;
    while seen.screen.is_none() {
        let event = phone.next_event(seen.subscription).await;
        seen.apply(&event);
    }
    let asked = tokio::time::Instant::now();
    assert_eq!(
        phone
            .call("chatTerminal.keys", keys(&seen, 1, &["down"]))
            .await,
        Err(ApiError::Busy {
            reason: BusyReason::ScreenBusy
        })
    );
    assert!(asked.elapsed() >= Duration::from_millis(2_500));
    assert!(
        !contains(&typed(&computer, 1), b"\x1b[B"),
        "nothing pressed"
    );
    std::fs::remove_file(&hold).unwrap();
    typed_until(&computer, 1, b"\r\x1b").await;
    phone
        .call("chatTerminal.keys", keys(&seen, 2, &["down"]))
        .await
        .unwrap();
    typed_until(&computer, 1, b"\x1b[B").await;
    computer.served.stop().await;
}

/// A phone given the terminal asks for that of a conversation the daemon does not run: a tab on
/// the app's own engine, or a Claude Code in the account's Linux.
pub(crate) async fn not_hosted(computer: &Computer, phone: &mut PhoneLink, chat: Value) {
    set(computer, phone, Some(true), Some(true)).await;
    declare(phone).await;
    assert_eq!(
        phone.call("chatTerminal.open", json!({"chat": chat})).await,
        Err(ApiError::Unsupported {
            what: "notHosted".to_owned()
        })
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_person_at_the_computer_sends_a_phone_away_and_it_may_come_back() {
    let (computer, mut phone, host, chat) = ready().await;
    let mut seen = open(&mut phone, &chat).await;
    seen.until_shown(&mut phone, DRAWN).await;
    let end = cm_proto::PhoneTerminalTarget {
        phone: phone.id.clone(),
        host: host.clone(),
    };
    computer
        .served
        .app
        .call::<method::RemotePhoneTerminalEnd>(end.clone())
        .await
        .unwrap();
    let ended = seen.until_kind(&mut phone, "ended").await;
    assert_eq!(ended["reason"], "closedOnComputer");
    assert_eq!(
        phone
            .call("chatTerminal.keys", keys(&seen, 1, &["enter"]))
            .await,
        Err(ApiError::NotFound {
            what: Missing::Terminal
        })
    );
    let deadline = tokio::time::Instant::now() + WAIT;
    while !host_view(&computer, &host).await.phone_terminals.is_empty() {
        assert!(tokio::time::Instant::now() < deadline, "still named");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    // Nothing to end is no error; and the phone may open it again.
    computer
        .served
        .app
        .call::<method::RemotePhoneTerminalEnd>(end)
        .await
        .unwrap();
    let mut again = open(&mut phone, &chat).await;
    again.until_shown(&mut phone, DRAWN).await;
    computer.served.stop().await;
}
