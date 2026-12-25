//! Stream mode: after a stream method succeeds, its connection carries only these messages
//! plus DATA and STDERR frames. `chat.watch` is the exception: it carries
//! [`crate::ChatWatchEvent`]s and no DATA, and takes only `close` from the client.

use cm_model::{Provider, SessionId};
use serde::{Deserialize, Serialize};

use crate::chat_host::{ChatHostDetachReason, ChatHostReplay};
use crate::desktop_app::DesktopInstallProgress;
use crate::error::ApiError;
use crate::event::Notice;
use crate::status::BootPhase;

/// Most arguments a program may be started with.
pub const MAX_ARGS: usize = 4096;
/// Most bytes in all arguments together.
pub const MAX_ARGS_BYTES: usize = 256 * 1024;
/// Most log lines `logs.tail` returns before following.
pub const MAX_TAIL_LINES: u32 = 10_000;
/// Largest encoded PNG accepted by an interactive Claude terminal.
pub const MAX_PASTE_IMAGE_BYTES: usize = 8 * 1024 * 1024;
/// Bounds decoded clipboard images before allocating their pixels.
pub const MAX_PASTE_IMAGE_PIXELS: u64 = 16 * 1024 * 1024;
pub const MAX_PASTE_IMAGE_DIMENSION: u32 = 8192;

/// Parameters of `terminal.attach`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct AttachParams {
    pub instance: String,
    pub program: Program,
    /// Absolute Mac path; the session starts at the same path inside the account.
    pub cwd: String,
    /// Present for an interactive terminal; absent for piped input and output.
    #[serde(default)]
    pub tty: Option<TtyRequest>,
    #[serde(default)]
    pub env: TerminalEnv,
    #[serde(default)]
    pub origin: String,
    /// The client puts what programs copy (OSC 52) on this computer's clipboard when it gets
    /// a `clipboard` event. Without it, those sequences reach the terminal unchanged.
    #[serde(default)]
    pub clipboard: bool,
    /// Claude opened this session itself, as a sub-session of another conversation: it
    /// counts toward the account's task limit while it is open (`docs/delegation.md`〈同時進行的任務〉).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub sub_session: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum Program {
    Claude {
        #[serde(default)]
        args: Vec<String>,
    },
    /// A login shell, or the given command when `argv` is set.
    Shell {
        #[serde(default)]
        argv: Option<Vec<String>>,
    },
}

/// The command by which Codex's own program goes in an account's Linux.
const CODEX: &str = "codex";

impl Program {
    /// Codex's own program with `args`. It is a command like any other here: a client or a daemon
    /// from before it would not read a kind of its own.
    pub fn codex(args: Vec<String>) -> Self {
        let argv = std::iter::once(CODEX.to_owned()).chain(args).collect();
        Self::Shell { argv: Some(argv) }
    }

    /// Whose own program it is; none of a shell and of any other command.
    pub fn provider(&self) -> Option<Provider> {
        match self {
            Self::Claude { .. } => Some(Provider::Claude),
            Self::Shell { argv } => {
                let command = argv.as_ref()?.first()?;
                (command == CODEX).then_some(Provider::Codex)
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TtyRequest {
    pub cols: u16,
    pub rows: u16,
    /// Value for `TERM`; defaults to `xterm-256color` when empty.
    #[serde(default)]
    pub term: String,
}

/// The only environment variables a client may pass to a session.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct TerminalEnv {
    pub colorterm: Option<String>,
    pub term_program: Option<String>,
    pub term_program_version: Option<String>,
    /// Claude Code's fullscreen interface (`CLAUDE_CODE_NO_FLICKER`): as the person set it in
    /// their shell, or `0` from the `cm` command line where Claude Code would keep the classic
    /// one (iTerm2's `tmux -CC`, a Windows computer reached over SSH). Wins over the
    /// account's launch option.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub claude_code_no_flicker: Option<String>,
    /// `CLAUDE_CODE_DISABLE_ALTERNATE_SCREEN`, as the person set it in their shell.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub claude_code_disable_alternate_screen: Option<String>,
    /// `CLAUDE_CODE_ALT_SCREEN_FULL_REPAINT`: `1` from a Windows console, whose incremental
    /// redraws Claude Code in Linux cannot see to work around, unless the person set it.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub claude_code_alt_screen_full_repaint: Option<String>,
}

impl TerminalEnv {
    /// Each variable with its value, in a fixed order.
    pub fn variables(&self) -> [(&'static str, &Option<String>); 6] {
        [
            ("COLORTERM", &self.colorterm),
            ("TERM_PROGRAM", &self.term_program),
            ("TERM_PROGRAM_VERSION", &self.term_program_version),
            ("CLAUDE_CODE_NO_FLICKER", &self.claude_code_no_flicker),
            (
                "CLAUDE_CODE_DISABLE_ALTERNATE_SCREEN",
                &self.claude_code_disable_alternate_screen,
            ),
            (
                "CLAUDE_CODE_ALT_SCREEN_FULL_REPAINT",
                &self.claude_code_alt_screen_full_repaint,
            ),
        ]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TtySize {
    pub cols: u16,
    pub rows: u16,
}

/// Result of `terminal.attach`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Attached {
    pub session_id: SessionId,
}

/// Parameters of `logs.tail`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TailLogs {
    pub lines: u32,
    /// Keep the stream open and send new lines as they are written.
    #[serde(default)]
    pub follow: bool,
}

/// Result of `logs.tail`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Tailing {}

/// Daemon to client.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum StreamEvent {
    /// The account is still starting.
    Progress {
        phase: BootPhase,
    },
    /// Output follows as DATA (and STDERR) frames.
    Ready {},
    /// `desktop.open`: the app is being installed in Linux.
    DesktopInstalling(DesktopInstallProgress),
    /// `desktop.open`: a link for the session's app; hand it to the session. For Claude
    /// Desktop, the `claude://` link a sign-in in the account's browser returns with
    /// (`cm_desktop_wire::ToGuest::OpenUri`); for Google Chrome, a web page, http or https, or a
    /// file of a shared folder as a `file://` link the daemon made (`ToGuest::OpenPage`).
    DesktopOpenUri {
        url: String,
        /// A program in Linux asked for the page, not the person: showing it must not take
        /// the keyboard focus.
        #[serde(
            default,
            rename = "fromGuest",
            skip_serializing_if = "std::ops::Not::not"
        )]
        #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
        from_guest: bool,
    },
    Notice(Notice),
    /// A program in Linux copied `text` (at most 1 MiB); put it on the clipboard. Only for
    /// clients that attached with `clipboard`.
    Clipboard {
        text: String,
    },
    /// Completes one image paste without ending the terminal.
    ImagePasted {
        id: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<ApiError>,
    },
    /// Last message before the daemon closes the stream.
    Exit(ExitStatus),
    /// The stream failed; the daemon closes it next.
    Error(ApiError),
    /// First message of `chatHost.attach`; the replay follows, then `live`.
    Replay(ChatHostReplay),
    /// A held terminal's size from here on: write the output before it first.
    Resize(TtySize),
    /// The replay is over: output from position `next` on is live.
    Live {
        #[cfg_attr(feature = "ts", ts(type = "number"))]
        next: u64,
    },
    /// `chatHost.attach` of a conversation the daemon runs: its `claude` ends, or ended, and the
    /// conversation goes on in a new one. `detached` (`relaunched`) follows once that one
    /// starts; `exit` if none does.
    Relaunching {},
    /// The daemon let go of this viewer of a held session and closes the stream next; the
    /// program goes on.
    Detached {
        reason: ChatHostDetachReason,
    },
}

/// Client to daemon. Input travels as DATA frames.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum StreamCommand {
    Resize(TtySize),
    /// An image for this ready interactive Claude session; input is not submitted.
    PasteImage {
        id: u32,
        #[serde(rename = "pngBase64")]
        png_base64: String,
    },
    /// No more input; the session sees end of file.
    Eof {},
    /// Only `INT`, `TERM`, and `HUP`, and only without a terminal.
    Signal(Signal),
    /// Detach; the session is ended.
    Close {},
    /// Leave a held session running; the daemon closes the stream. For a session no chat
    /// host holds, the same as `close`.
    Detach {},
    /// The pane takes the terminal's size back from the phone that has it (`ChatHost`'s
    /// `terminalFit`): the size its last `resize` asked for goes before any input after this.
    /// Ignored for anything but a held chat's terminal.
    TakeSize {},
}

impl std::fmt::Debug for StreamCommand {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::PasteImage { id, png_base64 } => formatter
                .debug_struct("PasteImage")
                .field("id", id)
                .field("encoded_bytes", &png_base64.len())
                .finish_non_exhaustive(),
            Self::Resize(size) => formatter.debug_tuple("Resize").field(size).finish(),
            Self::Signal(signal) => formatter.debug_tuple("Signal").field(signal).finish(),
            Self::Eof {} => formatter.write_str("Eof"),
            Self::Close {} => formatter.write_str("Close"),
            Self::Detach {} => formatter.write_str("Detach"),
            Self::TakeSize {} => formatter.write_str("TakeSize"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum ExitStatus {
    Code(i32),
    Signal(Signal),
}

impl ExitStatus {
    /// The shell convention: the exit code, or 128 plus the signal number.
    pub fn shell_code(self) -> i32 {
        match self {
            Self::Code(code) => code,
            Self::Signal(signal) => 128 + signal.number(),
        }
    }
}

/// Signals whose numbers are the same on macOS and Linux.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "UPPERCASE")]
pub enum Signal {
    Hup,
    Int,
    Quit,
    Ill,
    Trap,
    Abrt,
    Fpe,
    Kill,
    Segv,
    Pipe,
    Alrm,
    Term,
}

impl Signal {
    pub const ALL: [Signal; 12] = [
        Self::Hup,
        Self::Int,
        Self::Quit,
        Self::Ill,
        Self::Trap,
        Self::Abrt,
        Self::Fpe,
        Self::Kill,
        Self::Segv,
        Self::Pipe,
        Self::Alrm,
        Self::Term,
    ];

    pub fn number(self) -> i32 {
        match self {
            Self::Hup => 1,
            Self::Int => 2,
            Self::Quit => 3,
            Self::Ill => 4,
            Self::Trap => 5,
            Self::Abrt => 6,
            Self::Fpe => 8,
            Self::Kill => 9,
            Self::Segv => 11,
            Self::Pipe => 13,
            Self::Alrm => 14,
            Self::Term => 15,
        }
    }

    pub fn from_number(number: i32) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|signal| signal.number() == number)
    }

    /// Whether a client may forward this signal to a session without a terminal.
    pub fn is_forwardable(self) -> bool {
        matches!(self, Self::Int | Self::Term | Self::Hup)
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;
    use serde_json::json;

    use super::*;

    #[test]
    fn image_paste_has_a_bounded_wire_shape_and_redacted_debug() {
        let command = StreamCommand::PasteImage {
            id: 7,
            png_base64: "sensitive-image-content".into(),
        };
        let wire = serde_json::to_value(&command).unwrap();
        assert_eq!(
            wire,
            json!({"pasteImage": {"id": 7, "pngBase64": "sensitive-image-content"}})
        );
        assert_eq!(
            serde_json::from_value::<StreamCommand>(wire).unwrap(),
            command
        );
        let debug = format!("{command:?}");
        assert!(!debug.contains("sensitive-image-content"));
        assert!(debug.contains("encoded_bytes: 23"));
        let reply = StreamEvent::ImagePasted { id: 7, error: None };
        assert_eq!(
            serde_json::to_value(reply).unwrap(),
            json!({"imagePasted": {"id": 7}})
        );
        assert!(
            serde_json::from_str::<StreamCommand>(
                r#"{"pasteImage":{"id":7,"id":8,"pngBase64":"x"}}"#
            )
            .is_err()
        );
        assert!(
            serde_json::from_str::<StreamCommand>(r#"{"pasteImage":{"id":-1,"pngBase64":"x"}}"#)
                .is_err()
        );
    }

    #[test]
    fn codexs_own_program_is_a_command_that_says_whose_it_is() {
        let resumed = Program::codex(vec!["resume".into(), "a b".into()]);
        assert_eq!(
            serde_json::to_value(&resumed).unwrap(),
            json!({"shell": {"argv": ["codex", "resume", "a b"]}})
        );
        let command = |argv: &[&str]| Program::Shell {
            argv: Some(argv.iter().map(|word| (*word).to_owned()).collect()),
        };
        for (program, provider) in [
            (Program::Claude { args: Vec::new() }, Some(Provider::Claude)),
            (resumed, Some(Provider::Codex)),
            (Program::codex(Vec::new()), Some(Provider::Codex)),
            (Program::Shell { argv: None }, None),
            (command(&[]), None),
            (command(&["claude"]), None),
            (command(&["sh", "-c", "codex"]), None),
        ] {
            assert_eq!(program.provider(), provider, "{program:?}");
        }
    }

    #[test]
    fn stream_messages_have_the_documented_shapes() {
        let cases = [
            (
                serde_json::to_value(StreamEvent::Progress {
                    phase: BootPhase::StartingLinux,
                }),
                json!({"progress": {"phase": "startingLinux"}}),
            ),
            (
                serde_json::to_value(StreamEvent::Ready {}),
                json!({"ready": {}}),
            ),
            (
                serde_json::to_value(StreamEvent::Clipboard { text: "hi".into() }),
                json!({"clipboard": {"text": "hi"}}),
            ),
            (
                serde_json::to_value(StreamEvent::Exit(ExitStatus::Code(7))),
                json!({"exit": {"code": 7}}),
            ),
            (
                serde_json::to_value(StreamEvent::Exit(ExitStatus::Signal(Signal::Int))),
                json!({"exit": {"signal": "INT"}}),
            ),
            (
                serde_json::to_value(StreamCommand::Resize(TtySize { cols: 80, rows: 24 })),
                json!({"resize": {"cols": 80, "rows": 24}}),
            ),
            (
                serde_json::to_value(StreamCommand::Eof {}),
                json!({"eof": {}}),
            ),
            (
                serde_json::to_value(StreamCommand::Signal(Signal::Term)),
                json!({"signal": "TERM"}),
            ),
            (
                serde_json::to_value(StreamCommand::Close {}),
                json!({"close": {}}),
            ),
        ];
        for (actual, expected) in cases {
            assert_eq!(actual.unwrap(), expected);
        }
    }

    #[test]
    fn programs_have_the_documented_shapes() {
        let claude: Program =
            serde_json::from_value(json!({"claude": {"args": ["-p", "hi"]}})).unwrap();
        assert_eq!(
            claude,
            Program::Claude {
                args: vec!["-p".into(), "hi".into()]
            }
        );
        let shell: Program = serde_json::from_value(json!({"shell": {"argv": null}})).unwrap();
        assert_eq!(shell, Program::Shell { argv: None });
    }

    #[test]
    fn older_clients_do_not_take_clipboard_writes() {
        let params: AttachParams = serde_json::from_value(json!({
            "instance": "work",
            "program": {"shell": {"argv": null}},
            "cwd": "/Users/me/app",
        }))
        .unwrap();
        assert!(!params.clipboard);
    }

    #[test]
    fn signal_exits_follow_the_shell_convention() {
        assert_eq!(ExitStatus::Signal(Signal::Int).shell_code(), 130);
        assert_eq!(ExitStatus::Signal(Signal::Term).shell_code(), 143);
        assert_eq!(ExitStatus::Code(7).shell_code(), 7);
        for signal in Signal::ALL {
            assert_eq!(Signal::from_number(signal.number()), Some(signal));
        }
        assert_eq!(Signal::from_number(10), None);
    }
}
