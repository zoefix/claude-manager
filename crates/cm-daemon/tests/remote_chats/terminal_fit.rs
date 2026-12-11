//! A conversation's terminal following the phone's width, the whole way (`remote.md`, 終端機跟著
//! 手機): a phone that declares `chatTerminalFit` opens the terminal at its own size and gets its
//! first screen drawn for it, claims it again as its screen changes, and hears whose the size
//! is; the computer's pane keeps its own size aside and takes it back when it attaches, when
//! someone types there or from its banner; the phone letting go gives it back. The wheel goes
//! as the program takes the mouse. A phone that did not declare it reads what it read before.

use std::time::Duration;

use cm_client::HeldEvent;
use cm_proto::TtySize;
use cm_remote::api::ApiError;
use serde_json::{Value, json};

use crate::common::WAIT;
use crate::setup::{Computer, PhoneLink};
use crate::support::{SESSION, contains, file_until};
use crate::terminal::{DRAWN, Seen, host_view, keys, set, started, typed, typed_until};

fn size(cols: u16, rows: u16) -> TtySize {
    TtySize { cols, rows }
}

async fn declare(phone: &mut PhoneLink, features: &[&str]) -> Value {
    phone
        .call(
            "computer.get",
            json!({"chat": {"protocol": 1}, "features": features}),
        )
        .await
        .unwrap()
}

/// A computer, a phone that may use the terminal and declared `features`, and a conversation of
/// the daemon's: the computer, the phone, the host and the conversation as JSON.
async fn ready(features: &[&str]) -> (Computer, PhoneLink, String, Value) {
    let mut computer = Computer::start().await;
    let mut phone = computer.pair().await;
    set(&computer, &phone, Some(true), Some(true)).await;
    declare(&mut phone, features).await;
    let (host, chat) = started(&computer, SESSION, 1).await;
    (computer, phone, host, chat)
}

async fn open_at(phone: &mut PhoneLink, chat: &Value, cols: u16, rows: u16) -> (Value, Seen) {
    let opened = phone
        .call(
            "chatTerminal.open",
            json!({"chat": chat, "size": {"cols": cols, "rows": rows}}),
        )
        .await
        .unwrap();
    let seen = Seen::of(&opened);
    (opened, seen)
}

/// The sizes the fake Claude Code saw, in order, as `cols rows`.
fn sizes_seen(computer: &Computer, run: u32) -> Vec<String> {
    let file = computer.served.run.ctl_file(&format!("claude-{run}.size"));
    std::fs::read_to_string(file)
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

async fn until_seen_size(computer: &Computer, run: u32, cols: u16, rows: u16) {
    let wanted = format!("{cols} {rows}");
    let file = computer.served.run.ctl_file(&format!("claude-{run}.size"));
    file_until(&file, |bytes| {
        String::from_utf8_lossy(bytes).lines().last() == Some(wanted.as_str())
    })
    .await;
}

/// The stream's events until an `owner`, applied on the way; its word.
async fn next_owner(seen: &mut Seen, phone: &mut PhoneLink) -> String {
    let event = seen.until_kind(phone, "owner").await;
    event["owner"].as_str().unwrap().to_owned()
}

/// The stream's events until a `resize` to `cols` by `rows`, applied on the way.
async fn until_resized(seen: &mut Seen, phone: &mut PhoneLink, cols: u16, rows: u16) {
    loop {
        let event = seen.until_kind(phone, "resize").await;
        if event["cols"] == cols && event["rows"] == rows {
            return;
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_phone_has_the_terminal_at_its_width_until_the_pane_takes_it_back() {
    let (computer, mut phone, host, chat) = ready(&["chatTerminal", "chatTerminalFit"]).await;
    let run = &computer.served.run;
    let pane = run.terminal(&host).await;
    pane.control().resize(100, 30).await.unwrap();
    run.until_size(&host, size(100, 30)).await;

    // Opened at its size: the terminal takes it before the first screen, which Claude Code drew
    // for it.
    let (opened, mut seen) = open_at(&mut phone, &chat, 46, 20).await;
    assert_eq!(
        (opened["cols"].as_u64(), opened["rows"].as_u64()),
        (Some(46), Some(20))
    );
    let first = loop {
        let event = phone.next_event(seen.subscription).await;
        seen.apply(&event);
        if event["kind"] == "screen" && event["part"] == event["parts"] {
            break event;
        }
    };
    assert_eq!(
        (first["cols"].as_u64(), first["rows"].as_u64()),
        (Some(46), Some(20))
    );
    assert!(seen.text().contains("size 46x20"), "{}", seen.text());
    assert!(seen.text().contains(DRAWN), "{}", seen.text());
    assert_eq!(next_owner(&mut seen, &mut phone).await, "self");
    assert_eq!(run.size_of(&host).await, Some(size(46, 20)));
    until_seen_size(&computer, 1, 46, 20).await;
    let fit = host_view(&computer, &host).await.terminal_fit.unwrap();
    assert_eq!(
        (fit.phone.as_str(), fit.cols, fit.rows),
        (phone.id.as_str(), 46, 20)
    );

    // The pane resized meanwhile: kept aside, the phone keeps the terminal.
    pane.control().resize(110, 32).await.unwrap();
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert_eq!(run.size_of(&host).await, Some(size(46, 20)));

    // Someone types in the pane: its size comes back before what it typed.
    let control = pane.control();
    control.take_size().await.unwrap();
    control
        .send_input(bytes::Bytes::from_static(b"x"))
        .await
        .unwrap();
    run.until_size(&host, size(110, 32)).await;
    typed_until(&computer, 1, b"x").await;
    assert_eq!(next_owner(&mut seen, &mut phone).await, "desktop");
    until_resized(&mut seen, &mut phone, 110, 32).await;
    assert!(host_view(&computer, &host).await.terminal_fit.is_none());

    // The phone's screen changed: it takes the size again, the last of a burst going last.
    for rows in [18, 19, 17] {
        let claim = json!({"terminal": seen.terminal, "cols": 40, "rows": rows});
        phone.call("chatTerminal.size", claim).await.unwrap();
    }
    assert_eq!(next_owner(&mut seen, &mut phone).await, "self");
    until_resized(&mut seen, &mut phone, 40, 17).await;
    run.until_size(&host, size(40, 17)).await;

    // A pane attaching anew takes it back too.
    let mut again = run.terminal(&host).await;
    assert_eq!(next_owner(&mut seen, &mut phone).await, "desktop");
    run.until_size(&host, size(110, 32)).await;
    drop(pane);

    // Letting go gives the pane its size back.
    let claim = json!({"terminal": seen.terminal, "cols": 46, "rows": 20});
    phone
        .call("chatTerminal.size", claim.clone())
        .await
        .unwrap();
    assert_eq!(next_owner(&mut seen, &mut phone).await, "self");
    run.until_size(&host, size(46, 20)).await;
    let release = json!({"terminal": seen.terminal});
    phone.call("chatTerminal.release", release).await.unwrap();
    assert_eq!(next_owner(&mut seen, &mut phone).await, "desktop");
    run.until_size(&host, size(110, 32)).await;

    // The pane goes: nobody has the size, and the phone hears so.
    again.control().detach().await.unwrap();
    while !matches!(
        tokio::time::timeout(WAIT, again.next_event())
            .await
            .unwrap(),
        None | Some(HeldEvent::Detached(_))
    ) {}
    assert_eq!(next_owner(&mut seen, &mut phone).await, "none");

    // Without a pane, the phone closing leaves the terminal at the default.
    phone.call("chatTerminal.size", claim).await.unwrap();
    assert_eq!(next_owner(&mut seen, &mut phone).await, "self");
    run.until_size(&host, size(46, 20)).await;
    phone
        .call("chatTerminal.close", json!({"terminal": seen.terminal}))
        .await
        .unwrap();
    run.until_size(&host, size(120, 40)).await;
    assert!(host_view(&computer, &host).await.terminal_fit.is_none());
    computer.served.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_pane_takes_the_size_back_from_its_banner_and_a_new_claude_keeps_the_phones() {
    let (computer, mut phone, host, chat) = ready(&["chatTerminal", "chatTerminalFit"]).await;
    let run = &computer.served.run;
    let pane = run.terminal(&host).await;
    pane.control().resize(100, 30).await.unwrap();
    run.until_size(&host, size(100, 30)).await;
    let (_, mut seen) = open_at(&mut phone, &chat, 46, 20).await;
    assert_eq!(next_owner(&mut seen, &mut phone).await, "self");

    // The banner's button: the pane's size, nothing typed.
    pane.control().take_size().await.unwrap();
    assert_eq!(next_owner(&mut seen, &mut phone).await, "desktop");
    run.until_size(&host, size(100, 30)).await;

    // A new `claude` (full access on) starts at the size of the phone that has it.
    let claim = json!({"terminal": seen.terminal, "cols": 46, "rows": 20});
    phone.call("chatTerminal.size", claim).await.unwrap();
    assert_eq!(next_owner(&mut seen, &mut phone).await, "self");
    run.until_size(&host, size(46, 20)).await;
    let old = seen.generation;
    let full = json!({"chat": chat, "key": "p-bypass",
        "action": {"kind": "setMode", "mode": "bypass", "confirmDangerous": true}});
    phone.call("chat.command", full).await.unwrap();
    seen.until_kind(&mut phone, "relaunching").await;
    while seen.screen.is_none() || seen.generation == old {
        let event = phone.next_event(seen.subscription).await;
        seen.apply(&event);
    }
    assert_eq!(next_owner(&mut seen, &mut phone).await, "self");
    file_until(&run.ctl_file("claude-2.size"), |bytes| !bytes.is_empty()).await;
    assert_eq!(
        sizes_seen(&computer, 2).first().map(String::as_str),
        Some("46 20")
    );
    assert_eq!(run.size_of(&host).await, Some(size(46, 20)));
    // The pane, let go for the new `claude`, watches it as the app does: it takes nothing back.
    let mut pane = pane;
    while !matches!(
        tokio::time::timeout(WAIT, pane.next_event()).await.unwrap(),
        None | Some(HeldEvent::Detached(_))
    ) {}
    let back = run.terminal(&host).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(run.size_of(&host).await, Some(size(46, 20)));
    assert!(host_view(&computer, &host).await.terminal_fit.is_some());
    drop(back);
    computer.served.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_wheel_goes_as_the_program_takes_the_mouse_and_counts_apart() {
    let (computer, mut phone, _host, chat) = ready(&["chatTerminal", "chatTerminalFit"]).await;
    let run = &computer.served.run;
    let (_, mut seen) = open_at(&mut phone, &chat, 46, 20).await;
    seen.until_shown(&mut phone, "size 46x20").await;

    run.screen(
        1,
        "a",
        "\x1b[?1000h\x1b[?1002h\x1b[?1003h\x1b[?1006hsgr on\r\n",
    );
    seen.until_shown(&mut phone, "sgr on").await;
    let wheel = keys(&seen, 1, &["wheelUp", "wheelDown"]);
    phone.call("chatTerminal.keys", wheel).await.unwrap();
    typed_until(&computer, 1, b"\x1b[<64;23;10M\x1b[<65;23;10M").await;

    run.screen(1, "b", "\x1b[?1006lx10 on\r\n");
    seen.until_shown(&mut phone, "x10 on").await;
    let wheel = keys(&seen, 2, &["wheelUp"]);
    phone.call("chatTerminal.keys", wheel).await.unwrap();
    typed_until(&computer, 1, b"\x1b[M`7*").await;

    run.screen(1, "c", "\x1b[?1003lmouse off\r\n");
    seen.until_shown(&mut phone, "mouse off").await;
    let before = typed(&computer, 1);
    let wheel = keys(&seen, 3, &["wheelDown"]);
    phone.call("chatTerminal.keys", wheel).await.unwrap();
    phone
        .call("chatTerminal.keys", keys(&seen, 4, &["enter"]))
        .await
        .unwrap();
    let after = typed_until(&computer, 1, &[before.as_slice(), b"\r"].concat()).await;
    assert_eq!(&after[before.len()..], b"\r", "the wheel went nowhere");

    // More wheel requests than a minute's requests, as long as the steps fit: 4 + 132 × 9.
    let mut n = 5;
    for _ in 0..132 {
        let wheel = keys(&seen, n, &["wheelUp"; 9]);
        let answer = phone.call("chatTerminal.keys", wheel).await;
        assert!(answer.is_ok(), "{n}: {answer:?}");
        n += 1;
    }
    let refused = phone
        .call("chatTerminal.keys", keys(&seen, n, &["wheelUp"; 16]))
        .await;
    assert!(
        matches!(refused, Err(ApiError::RateLimited { .. })),
        "{refused:?}"
    );
    // Requests of every other kind still go.
    let resync = json!({"terminal": seen.terminal});
    assert!(phone.call("chatTerminal.resync", resync).await.is_ok());
    computer.served.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn sizes_are_held_to_what_claude_code_reads_and_the_computer_keeps() {
    let (computer, mut phone, _host, chat) = ready(&["chatTerminal", "chatTerminalFit"]).await;
    let narrow = json!({"chat": chat, "size": {"cols": 29, "rows": 20}});
    assert_eq!(
        phone.call("chatTerminal.open", narrow).await,
        Err(ApiError::Invalid {
            field: "size".to_owned()
        })
    );
    let tall = json!({"chat": chat, "size": {"cols": 46, "rows": 201}});
    assert_eq!(
        phone.call("chatTerminal.open", tall).await,
        Err(ApiError::Invalid {
            field: "size".to_owned()
        })
    );
    let (_, seen) = open_at(&mut phone, &chat, 30, 8).await;
    for (cols, rows, field) in [(401, 20, "cols"), (46, 7, "rows")] {
        let claim = json!({"terminal": seen.terminal, "cols": cols, "rows": rows});
        assert_eq!(
            phone.call("chatTerminal.size", claim).await,
            Err(ApiError::Invalid {
                field: field.to_owned()
            })
        );
    }
    computer.served.stop().await;
}

/// A phone of the third version, without `chatTerminalFit`, reads every answer and event as it
/// did before, and may use none of what came after.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_phone_that_did_not_declare_it_reads_what_it_read_before() {
    let (computer, mut phone, host, chat) = ready(&["chatTerminal"]).await;
    let run = &computer.served.run;
    let info = declare(&mut phone, &["chatTerminal"]).await;
    assert_eq!(info["features"], json!(["chatTerminal"]));
    let methods = info["methods"].to_string();
    assert!(!methods.contains("chatTerminal.size") && !methods.contains("chatTerminal.release"));
    assert!(methods.contains("chatTerminal.keys"));
    let pane = run.terminal(&host).await;
    pane.control().resize(100, 30).await.unwrap();
    run.until_size(&host, size(100, 30)).await;

    let sized = json!({"chat": chat, "size": {"cols": 46, "rows": 20}});
    let unsupported = Err(ApiError::Unsupported {
        what: "chatTerminalFit".to_owned(),
    });
    assert_eq!(phone.call("chatTerminal.open", sized).await, unsupported);
    let opened = phone
        .call("chatTerminal.open", json!({"chat": chat}))
        .await
        .unwrap();
    let mut fields: Vec<&str> = opened
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    fields.sort_unstable();
    assert_eq!(
        fields,
        [
            "cols",
            "generation",
            "isDesktopWatching",
            "rows",
            "sequence",
            "subscription",
            "terminal"
        ]
    );
    let mut seen = Seen::of(&opened);
    seen.until_shown(&mut phone, DRAWN).await;
    let wheel = keys(&seen, 1, &["wheelUp"]);
    assert_eq!(phone.call("chatTerminal.keys", wheel).await, unsupported);
    let claim = json!({"terminal": seen.terminal, "cols": 46, "rows": 20});
    assert_eq!(phone.call("chatTerminal.size", claim).await, unsupported);
    let release = json!({"terminal": seen.terminal});
    assert_eq!(
        phone.call("chatTerminal.release", release).await,
        unsupported
    );
    assert_eq!(
        run.size_of(&host).await,
        Some(size(100, 30)),
        "never its size"
    );

    // The pane changes the size: the phone hears `resize`, and never whose it is.
    pane.control().take_size().await.unwrap();
    pane.control().resize(90, 28).await.unwrap();
    until_resized(&mut seen, &mut phone, 90, 28).await;
    run.screen(1, "z", "done here\r\n");
    seen.until_shown(&mut phone, "done here").await;
    let heard = phone.heard.join("\n");
    assert!(
        !contains(heard.as_bytes(), b"\"kind\":\"owner\""),
        "{heard}"
    );
    drop(pane);
    computer.served.stop().await;
}
