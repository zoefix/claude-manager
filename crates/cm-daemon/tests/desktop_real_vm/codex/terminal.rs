//! A terminal of the account, as `cm` and the app's terminal tabs open it, and the terminal of a
//! conversation, in which the person answers what only Claude Code itself asks.

use std::path::Path;
use std::time::{Duration, Instant};

use cm_chat_screen::Screen;
use cm_chat_screen::input::ENTER;
use cm_chat_screen::trust_prompt::{TAIL_ROWS, trust_prompt};
use cm_client::{HeldEvent, SessionEvent, attach, attach_chat_host};
use cm_proto::{
    AttachChatHost, AttachParams, ChatHostQuery, ChatHostRole, Program, TerminalEnv, TtyRequest,
    method,
};

use super::account::Account;

/// What an account in which nobody is signed in shows first.
const GREETING: &str = "claude code";
const SETTLE: Duration = Duration::from_secs(3);
/// A screen that stood still for so long is read, and answered.
const STILL: Duration = Duration::from_millis(700);

/// What Claude Code's terminal in `folder` shows once it is there.
pub async fn claude(account: &Account, folder: &Path, limit: Duration) -> Result<String, String> {
    let program = Program::Claude { args: Vec::new() };
    shown(account, program, folder, GREETING, limit).await
}

/// What the terminal of `program` in `folder` shows once it says `greeting`, small letters all,
/// without its colours and moves; it is closed again.
pub async fn shown(
    account: &Account,
    program: Program,
    folder: &Path,
    greeting: &str,
    limit: Duration,
) -> Result<String, String> {
    let params = AttachParams {
        instance: account.id.to_string(),
        program,
        cwd: folder.to_str().unwrap().into(),
        tty: Some(TtyRequest {
            cols: 120,
            rows: 40,
            term: String::new(),
        }),
        env: TerminalEnv::default(),
        origin: "desktop-real-vm".into(),
        clipboard: false,
        sub_session: false,
    };
    let mut session = attach(&account.options, params)
        .await
        .map_err(|error| format!("the terminal: {} {error}", error.code))?;
    let control = session.control();
    let mut output = Vec::new();
    let mut end = None;
    let mut listen = async |limit: Duration, until: &str| {
        let _ = tokio::time::timeout(limit, async {
            while let Some(event) = session.next_event().await {
                match event {
                    SessionEvent::Stdout(bytes) => output.extend_from_slice(&bytes),
                    SessionEvent::Exit(status) => end = Some(format!("it ended: {status:?}")),
                    SessionEvent::Failed(error) => end = Some(format!("{} {error}", error.code)),
                    _ => {}
                }
                if !until.is_empty() && plain(&output).to_lowercase().contains(until) {
                    return;
                }
            }
        })
        .await;
    };
    listen(limit, greeting).await;
    // The rest of the screen follows.
    listen(SETTLE, "").await;
    let _ = control.close().await;
    let shown = plain(&output);
    match end {
        Some(end) => Err(format!("{end}; it showed {shown:?}")),
        None => Ok(shown),
    }
}

/// Has Claude Code trust the folder of the conversation `session`, which it asks about before
/// anything else there: the arrow keys onto Yes, and Enter. How long the person needed.
pub async fn trust_folder(
    account: &Account,
    session: &str,
    limit: Duration,
) -> Result<Duration, String> {
    let hosts = account
        .window
        .call::<method::ChatHostList>(ChatHostQuery::default())
        .await
        .map_err(|error| format!("chatHost.list: {} {error}", error.code))?;
    let is_its = |host: &cm_proto::ChatHost| {
        host.chat
            .as_ref()
            .is_some_and(|chat| chat.session == session)
    };
    let host = hosts.into_iter().find(is_its).ok_or("it has no tab")?;
    let size = host.terminal.as_ref().and_then(|terminal| terminal.size);
    let size = size.ok_or("its terminal has no size")?;
    let mut screen = Screen::new(size.cols, size.rows).map_err(|error| error.to_string())?;
    let terminal = AttachChatHost {
        host: host.id,
        role: ChatHostRole::Terminal,
        after: None,
    };
    let mut terminal = attach_chat_host(&account.options, terminal)
        .await
        .map_err(|error| format!("chatHost.attach: {} {error}", error.code))?;
    let control = terminal.control();
    let press = async |key: &'static [u8]| {
        let sent = control.send_input(key.into()).await;
        sent.map_err(|error| format!("a key: {} {error}", error.code))
    };
    let began = Instant::now();
    let mut is_answered = false;
    while began.elapsed() < limit {
        let is_still = match tokio::time::timeout(STILL, terminal.next_event()).await {
            Err(_) => true,
            Ok(Some(HeldEvent::Stdout(bytes))) => {
                screen.feed(&bytes);
                false
            }
            Ok(Some(HeldEvent::Resize(size))) => {
                let resized = screen.resize(size.cols, size.rows);
                resized.map_err(|error| error.to_string())?;
                false
            }
            Ok(Some(HeldEvent::Exit(_) | HeldEvent::Failed(_) | HeldEvent::Detached(_)) | None) => {
                return Err(format!(
                    "its terminal ended; it showed {:?}",
                    rows_of(&screen)
                ));
            }
            Ok(Some(_)) => false,
        };
        match trust_prompt(&screen.tail(TAIL_ROWS)) {
            None if is_answered => return Ok(began.elapsed()),
            Some(prompt) if is_still && prompt.is_on_trust() => {
                press(ENTER).await?;
                is_answered = true;
            }
            Some(prompt) if is_still => {
                for key in prompt.moves_to_trust().unwrap_or_default() {
                    press(key).await?;
                }
            }
            _ => {}
        }
    }
    Err(format!(
        "it does not ask whether to trust the folder; it shows {:?}",
        rows_of(&screen)
    ))
}

fn rows_of(screen: &Screen) -> String {
    let rows = screen.tail(TAIL_ROWS);
    rows.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn is_up(shown: &Result<String, String>) -> bool {
    shown
        .as_ref()
        .is_ok_and(|shown| shown.to_lowercase().contains(GREETING))
}

fn plain(output: &[u8]) -> String {
    let text = String::from_utf8_lossy(output);
    let mut plain = String::new();
    let mut characters = text.chars().peekable();
    while let Some(character) = characters.next() {
        if character != '\u{1b}' {
            plain.push(if character.is_control() {
                ' '
            } else {
                character
            });
            continue;
        }
        let kind = characters.next();
        while let Some(next) = characters.next_if(|_| matches!(kind, Some('[' | ']'))) {
            let is_last = match kind {
                Some('[') => ('@'..='~').contains(&next),
                _ => next == '\u{7}' || next == '\u{1b}',
            };
            if is_last {
                break;
            }
        }
        // A move to the right stands for the blanks between two words.
        plain.push(' ');
    }
    plain.split_whitespace().collect::<Vec<_>>().join(" ")
}
