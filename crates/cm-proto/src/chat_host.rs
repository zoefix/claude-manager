//! Chat tabs whose programs the daemon holds for the app (`docs/daemon-chat/hosting.md`):
//! quitting the app or reloading its page leaves them running, and the app attaches to them
//! again (`chatHost.attach`, in [`stream`]).

mod stream;

use cm_chat_proto::ChatRef;
use cm_model::{ChatEngine, InstanceId, Provider};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::ApiError;
use crate::stream::{ExitStatus, TtySize};

pub use self::stream::{
    AttachChatHost, AttachTerminal, ChatHostAttached, ChatHostDetachReason, ChatHostReplay,
    ChatHostSlot,
};

/// Most of the person's hosts live at once: two sessions each, as many as one window may have
/// open. An ended host runs nothing and holds no place.
pub const MAX_CHAT_HOSTS: usize = 32;
/// Largest `record`, as JSON.
pub const MAX_CHAT_RECORD_BYTES: usize = 256 * 1024;
/// Deepest nesting of objects and arrays in a `record`.
pub const MAX_CHAT_RECORD_DEPTH: usize = 32;
/// Largest image `chatHost.putImage` keeps, decoded.
pub const MAX_CHAT_IMAGE_BYTES: usize = 8 * 1024 * 1024;
/// Most images one host keeps.
pub const MAX_CHAT_HOST_IMAGES: usize = 32;
/// Most bytes one host's images take together.
pub const MAX_CHAT_HOST_IMAGE_BYTES: usize = 64 * 1024 * 1024;
/// Most bytes every host's images take together.
pub const MAX_CHAT_IMAGES_BYTES: usize = 256 * 1024 * 1024;

/// A Claude chat tab's two programs: `claude`'s terminal and the bridge. A container of
/// programs, not a conversation: Claude Code's session id inside it changes with `/clear` or
/// a resume.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ChatHost {
    /// Made by the daemon; the tab's own id lives in `record`.
    pub id: String,
    pub instance: InstanceId,
    /// Whom its conversation is with, said when the host was made and never changed: all there is
    /// to go by until the conversation answers. Absent for Claude.
    #[serde(default, skip_serializing_if = "Provider::is_claude")]
    #[cfg_attr(feature = "ts", ts(as = "Option<Provider>", optional))]
    pub provider: Provider,
    /// Absolute Mac path the tab's sessions start in.
    pub cwd: String,
    pub record: ChatRecord,
    /// Changes with every `record`; `chatHost.update` names the one it replaces.
    pub revision: u32,
    /// The app version that created the host, as its hello said; another version resumes the
    /// conversation instead of attaching.
    pub app_version: String,
    pub state: ChatHostState,
    /// `null` until the role's first session starts, and after the daemon restarted.
    pub terminal: Option<ChatHostRoleStatus>,
    pub bridge: Option<ChatHostRoleStatus>,
    /// Which engine runs the tab's conversation: `app` until a `chat.start` with this `host`
    /// made it the daemon's, and for a host an earlier version ran on the app's own engine
    /// (stage 1, the app holding the logic and both roles). A tab never changes engine on the
    /// way.
    #[serde(default = "app_engine")]
    pub engine: ChatEngine,
    /// The conversation the daemon runs in it, the latest after a `/clear`; `null` on the
    /// app's engine.
    #[serde(default)]
    pub chat: Option<ChatRef>,
    /// Said by `chatHost.list` of an ended host: the daemon's conversation was a new one, nothing
    /// was ever sent in it, from any window or phone, no message waits, and the person neither
    /// named nor pinned it. There is nothing to go back to but what `record` holds. Absent
    /// otherwise, and from older daemons.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub is_blank: bool,
    /// The daemon's conversation lost its runner or a program under it: the daemon starts it
    /// again by itself, or gave up doing so. Absent otherwise, and from older daemons.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub recovery: Option<ChatHostRecovery>,
    /// Phones with this host's terminal open now, in the order they opened it. Absent when
    /// none has, and from older daemons.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", ts(as = "Option<Vec<ChatHostPhone>>", optional))]
    pub phone_terminals: Vec<ChatHostPhone>,
    /// A phone of `phoneTerminals` has the terminal at its own size: the pane shows it at that
    /// size, centred, until it takes its own back (`takeSize`). Absent while the pane or nobody
    /// has it, and from older daemons.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub terminal_fit: Option<ChatHostFit>,
    /// Said by `chatHost.list` alone, on one host of an answer that left some out: asking again
    /// with this as `after` gives those. Absent when none is left, everywhere else, and from
    /// older daemons.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub next: Option<String>,
}

/// The phone whose size a chat host's terminal has, and that size.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ChatHostFit {
    /// The paired phone's id, as in `phoneTerminals`.
    pub phone: String,
    pub cols: u16,
    pub rows: u16,
}

/// A phone looking at a chat host's terminal from afar (`chatTerminal.open`). It is no viewer of
/// it; one that asks has the terminal take its size (`terminalFit`) until the pane takes it back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ChatHostPhone {
    /// The paired phone's id, `phone` in `remote.*`.
    pub phone: String,
    pub name: crate::PhoneName,
    /// When it last pressed a key or sent a text here; absent until it does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub typed_at: Option<Timestamp>,
}

fn app_engine() -> ChatEngine {
    ChatEngine::App
}

impl ChatHost {
    /// Whether the daemon runs the conversation of `session` in this host now: a live host of
    /// the daemon's whose runner has it, its `claude` starting, running, not started yet, or
    /// being rebuilt. The app's sidebar decides it the same way (`daemonJoin.ts`'s
    /// `runsConversation`); `host_runs.json` holds the two to the same answers.
    pub fn runs_conversation(&self, session: &str) -> bool {
        if self.engine != ChatEngine::Daemon || self.state != ChatHostState::Live {
            return false;
        }
        let session = session.to_ascii_lowercase();
        if self
            .chat
            .as_ref()
            .is_none_or(|chat| chat.session != session)
        {
            return false;
        }
        let is_running = self.terminal.as_ref().is_none_or(|terminal| {
            matches!(
                terminal.state,
                ChatHostRoleState::Starting | ChatHostRoleState::Running
            )
        });
        is_running
            || self
                .recovery
                .as_ref()
                .is_some_and(|recovery| recovery.state == ChatRecoveryState::Rebuilding)
    }
}

/// How the daemon rebuilds a conversation it runs (`docs/daemon-chat/stage2.md`, 執行者當掉後的
/// 重建): its programs start again with `--resume` and its queue, as [繼續] would.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ChatHostRecovery {
    pub state: ChatRecoveryState,
    /// What ended under the conversation last.
    pub cause: ChatRecoveryCause,
    /// Rebuilds in a row so far, the one under way included.
    pub attempt: u32,
    /// When it came to this state.
    pub at: Timestamp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum ChatRecoveryState {
    /// Under way: the conversation goes on once Claude Code is back.
    Rebuilding,
    /// It broke too often in a short while: it stays ended until the person continues it.
    Stopped,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum ChatRecoveryCause {
    /// The daemon's own task that ran the conversation failed.
    RunnerFailed,
    /// The bridge ended though nothing asked it to.
    BridgeEnded,
    /// `claude` ended abnormally.
    ClaudeEnded,
    /// A rebuild could not start the programs again.
    StartFailed,
    #[serde(other)]
    Unknown,
}

/// The app's own data for a tab: a JSON object the daemon keeps across restarts without
/// reading it, within [`MAX_CHAT_RECORD_BYTES`] and [`MAX_CHAT_RECORD_DEPTH`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(transparent)]
pub struct ChatRecord(#[cfg_attr(feature = "ts", ts(type = "Record<string, unknown>"))] pub Value);

impl std::fmt::Debug for ChatRecord {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Drafts and waiting messages are the person's words; they stay out of logs.
        formatter.write_str("ChatRecord(..)")
    }
}

/// `live` from `chatHost.create` while a role's program starts or runs, `ended` once none
/// does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ChatHostState {
    Live,
    Ended {
        #[serde(rename = "endedBy")]
        ended_by: ChatHostEndedBy,
    },
}

/// Why a host's programs ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum ChatHostEndedBy {
    /// They ended by themselves, or a client closed them.
    Exited,
    /// The account stopped.
    InstanceStopping,
    /// The daemon ended them by its idle rules.
    Idle,
    /// The daemon started again, without them.
    DaemonRestarted,
    /// The person went on with the conversation in the account's Claude Desktop.
    ClaudeDesktop,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum ChatHostRole {
    /// `claude`'s terminal.
    Terminal,
    /// The bridge, on pipes.
    Bridge,
}

/// One role's held session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ChatHostRoleStatus {
    pub state: ChatHostRoleState,
    /// The oldest position a replay starts at: a byte offset in the terminal's output (older
    /// output survives only in its screen snapshot), or the bridge's oldest line number.
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub first: u64,
    /// The position the next output gets.
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub next: u64,
    /// The terminal's size now, kept while no window watches; `null` for the bridge.
    pub size: Option<TtySize>,
    /// A window is attached to it.
    pub has_viewer: bool,
    /// While `starting`: what the program waits for before it goes on with its conversation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub waits_for: Option<ChatHostWait>,
}

/// What keeps a conversation from being gone on with: its account's Claude Code would find only
/// a part or an old copy of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum ChatHostWait {
    /// The account's conversations are still moved to this computer.
    ConversationsMoving,
    /// This computer's folder of conversations is not mounted in the account's Linux yet.
    ConversationsNotMounted,
}

/// `starting → running → exited | failed`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ChatHostRoleState {
    /// The account is still starting, or the program is.
    Starting,
    Running,
    Exited {
        /// Absent when the program went with its account.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        status: Option<ExitStatus>,
    },
    /// The session could not start, or broke.
    Failed {
        error: ApiError,
    },
}

/// Parameters of `chatHost.list`: every account's hosts unless `instance` names one.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct ChatHostQuery {
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub instance: Option<String>,
    /// What an answer said as `next`: gives the hosts it left out. Only ever sent after such an
    /// answer: older daemons say none, and refuse this.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub after: Option<String>,
}

/// Parameters of `chatHost.create`, when a chat tab opens.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NewChatHost {
    pub instance: String,
    /// Absolute Mac path inside a folder shared with the account.
    pub cwd: String,
    pub record: ChatRecord,
    /// Whom its conversation will be with; without it, Claude where the account has it, else
    /// Codex.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub provider: Option<Provider>,
}

/// Parameters of `chatHost.update`: replaces `record` while the host is still at `revision`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UpdateChatHost {
    pub host: String,
    pub record: ChatRecord,
    pub revision: u32,
}

/// Names one host, for `chatHost.end`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ChatHostTarget {
    pub host: String,
}

/// Parameters of `chatHost.putImage`: base64 of a PNG, JPEG, GIF or WebP image of at most
/// [`MAX_CHAT_IMAGE_BYTES`] decoded, for a draft or a waiting message of the host's tab.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PutChatHostImage {
    pub host: String,
    pub data: String,
}

impl std::fmt::Debug for PutChatHostImage {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("PutChatHostImage")
            .field("host", &self.host)
            .field("encoded_bytes", &self.data.len())
            .finish_non_exhaustive()
    }
}

/// Result of `chatHost.putImage`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ChatHostImageAdded {
    pub id: String,
    /// `image/png`, `image/jpeg`, `image/gif` or `image/webp`, from the file's header.
    pub media_type: String,
}

/// Names one of a host's images, for `chatHost.image` and `chatHost.dropImage`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ChatHostImageTarget {
    pub host: String,
    pub image: String,
}

/// Result of `chatHost.image`: the image as it was put, in base64.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ChatHostImage {
    pub id: String,
    pub media_type: String,
    pub data: String,
}

impl std::fmt::Debug for ChatHostImage {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ChatHostImage")
            .field("id", &self.id)
            .field("media_type", &self.media_type)
            .field("encoded_bytes", &self.data.len())
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;
    use serde_json::json;

    use super::*;

    #[derive(Deserialize)]
    struct RunCase {
        name: String,
        host: ChatHost,
        session: String,
        runs: bool,
    }

    #[derive(Deserialize)]
    struct RunCases {
        cases: Vec<RunCase>,
    }

    /// The daemon tells which host runs a conversation as the app's sidebar does: every case of
    /// `host_runs.json`, whose answers the app's own rule wrote (`runsParity.test.ts`).
    #[test]
    fn a_host_runs_a_conversation_as_the_apps_sidebar_says() {
        let cases: RunCases =
            serde_json::from_str(include_str!("host_runs.json")).expect("the cases read");
        assert!(cases.cases.len() >= 10, "the cases are there");
        for case in &cases.cases {
            assert_eq!(
                case.host.runs_conversation(&case.session),
                case.runs,
                "{}",
                case.name
            );
        }
    }

    fn host() -> ChatHost {
        ChatHost {
            id: "h1".into(),
            instance: InstanceId::generate(),
            provider: Provider::Claude,
            cwd: "/Users/me/app".into(),
            record: ChatRecord(json!({"v": 1, "tab": "t1", "draft": "secret words"})),
            revision: 3,
            app_version: "0.1.41".into(),
            state: ChatHostState::Live,
            terminal: Some(ChatHostRoleStatus {
                state: ChatHostRoleState::Running,
                first: 0,
                next: 5_000_000_000,
                size: Some(TtySize {
                    cols: 120,
                    rows: 40,
                }),
                has_viewer: false,
                waits_for: None,
            }),
            bridge: None,
            engine: ChatEngine::App,
            chat: None,
            is_blank: false,
            recovery: None,
            phone_terminals: Vec::new(),
            terminal_fit: None,
            next: None,
        }
    }

    #[test]
    fn hosts_have_the_documented_shape() {
        let host = host();
        let wire = serde_json::to_value(&host).unwrap();
        assert_eq!(
            wire,
            json!({
                "id": "h1",
                "instance": host.instance,
                "cwd": "/Users/me/app",
                "record": {"v": 1, "tab": "t1", "draft": "secret words"},
                "revision": 3,
                "appVersion": "0.1.41",
                "state": {"kind": "live"},
                "terminal": {
                    "state": {"kind": "running"},
                    "first": 0,
                    "next": 5_000_000_000_u64,
                    "size": {"cols": 120, "rows": 40},
                    "hasViewer": false,
                },
                "bridge": null,
                "engine": "app",
                "chat": null,
            })
        );
        assert_eq!(serde_json::from_value::<ChatHost>(wire).unwrap(), host);
    }

    #[test]
    fn a_host_the_daemon_runs_names_its_conversation_and_older_ones_read_as_the_apps() {
        let session = "33333333-2222-4333-8444-555555555555";
        let mut daemons = host();
        daemons.engine = ChatEngine::Daemon;
        daemons.chat = Some(ChatRef {
            instance: daemons.instance.as_uuid().into(),
            session: session.into(),
        });
        let wire = serde_json::to_value(&daemons).unwrap();
        assert_eq!(wire["engine"], "daemon");
        assert_eq!(
            wire["chat"],
            json!({"instance": daemons.instance, "session": session})
        );
        assert_eq!(serde_json::from_value::<ChatHost>(wire).unwrap(), daemons);

        let mut older = serde_json::to_value(host()).unwrap();
        let fields = older.as_object_mut().unwrap();
        fields.remove("engine");
        fields.remove("chat");
        let read: ChatHost = serde_json::from_value(older).unwrap();
        assert_eq!(read.engine, ChatEngine::App);
        assert_eq!(read.chat, None);
    }

    /// A host of Claude's says nothing of a provider, and one that says nothing is Claude's, as
    /// before there was another.
    #[test]
    fn only_a_host_that_is_not_claudes_names_its_provider() {
        let claudes = host();
        let wire = serde_json::to_value(&claudes).unwrap();
        assert!(wire.get("provider").is_none(), "{wire}");
        assert_eq!(serde_json::from_value::<ChatHost>(wire).unwrap(), claudes);
        let mut codexs = host();
        codexs.provider = Provider::Codex;
        let wire = serde_json::to_value(&codexs).unwrap();
        assert_eq!(wire["provider"], "codex");
        assert_eq!(serde_json::from_value::<ChatHost>(wire).unwrap(), codexs);

        let new = json!({"instance": "claude2", "cwd": "/w", "record": {}});
        let read: NewChatHost = serde_json::from_value(new.clone()).unwrap();
        assert_eq!(read.provider, None);
        assert_eq!(serde_json::to_value(&read).unwrap(), new);
    }

    #[test]
    fn phones_at_the_terminal_are_told_only_while_there_are_some() {
        let mut watched = host();
        watched.phone_terminals = vec![
            ChatHostPhone {
                phone: "p1".into(),
                name: crate::PhoneName::new("Zoe 的 iPhone"),
                typed_at: Some("2026-12-09T08:00:00Z".parse().unwrap()),
            },
            ChatHostPhone {
                phone: "p2".into(),
                name: crate::PhoneName::new("Pixel"),
                typed_at: None,
            },
        ];
        let wire = serde_json::to_value(&watched).unwrap();
        assert_eq!(
            wire["phoneTerminals"],
            json!([
                {"phone": "p1", "name": "Zoe 的 iPhone", "typedAt": "2026-12-09T08:00:00Z"},
                {"phone": "p2", "name": "Pixel"},
            ])
        );
        assert_eq!(serde_json::from_value::<ChatHost>(wire).unwrap(), watched);
        assert!(
            !format!("{watched:?}").contains("Zoe"),
            "names stay out of logs"
        );
        let unwatched = serde_json::to_value(host()).unwrap();
        assert!(unwatched.get("phoneTerminals").is_none(), "{unwatched}");
    }

    #[test]
    fn a_phones_size_is_told_only_while_it_has_the_terminal() {
        let mut fitted = host();
        fitted.terminal_fit = Some(ChatHostFit {
            phone: "p1".into(),
            cols: 46,
            rows: 20,
        });
        let wire = serde_json::to_value(&fitted).unwrap();
        assert_eq!(
            wire["terminalFit"],
            json!({"phone": "p1", "cols": 46, "rows": 20})
        );
        assert_eq!(serde_json::from_value::<ChatHost>(wire).unwrap(), fitted);
        let plain = serde_json::to_value(host()).unwrap();
        assert!(plain.get("terminalFit").is_none(), "{plain}");
        let taken = serde_json::to_value(crate::StreamCommand::TakeSize {}).unwrap();
        assert_eq!(taken, json!({"takeSize": {}}));
    }

    #[test]
    fn an_answer_that_left_hosts_out_says_where_to_go_on() {
        let mut last = host();
        last.next = Some("where the rest starts".into());
        let wire = serde_json::to_value(&last).unwrap();
        assert_eq!(wire["next"], "where the rest starts");
        assert_eq!(serde_json::from_value::<ChatHost>(wire).unwrap(), last);
        let plain = serde_json::to_value(host()).unwrap();
        assert!(plain.get("next").is_none(), "absent when none is left");

        let query: ChatHostQuery =
            serde_json::from_value(json!({"instance": "work", "after": last.next})).unwrap();
        assert_eq!(query.instance.as_deref(), Some("work"));
        assert_eq!(query.after, last.next);
        assert_eq!(
            serde_json::to_value(&query).unwrap(),
            json!({"instance": "work", "after": "where the rest starts"})
        );
    }

    #[test]
    fn a_rebuild_is_told_only_while_there_is_one_and_unknown_words_still_read() {
        let mut rebuilt = host();
        rebuilt.recovery = Some(ChatHostRecovery {
            state: ChatRecoveryState::Rebuilding,
            cause: ChatRecoveryCause::BridgeEnded,
            attempt: 2,
            at: "2026-11-21T08:00:00Z".parse().unwrap(),
        });
        let wire = serde_json::to_value(&rebuilt).unwrap();
        assert_eq!(
            wire["recovery"],
            json!({"state": "rebuilding", "cause": "bridgeEnded", "attempt": 2,
                "at": "2026-11-21T08:00:00Z"})
        );
        assert_eq!(serde_json::from_value::<ChatHost>(wire).unwrap(), rebuilt);
        let plain = serde_json::to_value(host()).unwrap();
        assert!(plain.get("recovery").is_none(), "absent when there is none");

        let later = json!({"state": "paused", "cause": "somethingElse", "attempt": 1,
            "at": "2026-11-21T08:00:00Z"});
        let read: ChatHostRecovery = serde_json::from_value(later).unwrap();
        assert_eq!(
            (read.state, read.cause),
            (ChatRecoveryState::Unknown, ChatRecoveryCause::Unknown)
        );
    }

    #[test]
    fn states_say_why_a_host_ended() {
        let cases = [
            (
                ChatHostState::Ended {
                    ended_by: ChatHostEndedBy::InstanceStopping,
                },
                json!({"kind": "ended", "endedBy": "instance_stopping"}),
            ),
            (
                ChatHostState::Ended {
                    ended_by: ChatHostEndedBy::DaemonRestarted,
                },
                json!({"kind": "ended", "endedBy": "daemon_restarted"}),
            ),
            (
                ChatHostState::Ended {
                    ended_by: ChatHostEndedBy::ClaudeDesktop,
                },
                json!({"kind": "ended", "endedBy": "claude_desktop"}),
            ),
        ];
        for (state, wire) in cases {
            assert_eq!(serde_json::to_value(state).unwrap(), wire);
            assert_eq!(
                serde_json::from_value::<ChatHostState>(wire).unwrap(),
                state
            );
        }
        let roles = [
            (ChatHostRoleState::Starting, json!({"kind": "starting"})),
            (
                ChatHostRoleState::Exited {
                    status: Some(ExitStatus::Code(0)),
                },
                json!({"kind": "exited", "status": {"code": 0}}),
            ),
            (
                ChatHostRoleState::Exited { status: None },
                json!({"kind": "exited"}),
            ),
            (
                ChatHostRoleState::Failed {
                    error: ApiError::internal("broke"),
                },
                json!({"kind": "failed", "error": {"code": "internal", "message": "broke"}}),
            ),
        ];
        for (state, wire) in roles {
            assert_eq!(serde_json::to_value(&state).unwrap(), wire);
            assert_eq!(
                serde_json::from_value::<ChatHostRoleState>(wire).unwrap(),
                state
            );
        }
    }

    #[test]
    fn requests_refuse_unknown_fields() {
        let query: ChatHostQuery = serde_json::from_value(json!({})).unwrap();
        assert_eq!(query, ChatHostQuery::default());
        assert_eq!(serde_json::to_value(&query).unwrap(), json!({}));
        let update: UpdateChatHost =
            serde_json::from_value(json!({"host": "h1", "record": {"v": 1}, "revision": 4}))
                .unwrap();
        assert_eq!(update.revision, 4);
        assert!(
            serde_json::from_value::<UpdateChatHost>(
                json!({"host": "h1", "record": {}, "revision": 4, "force": true})
            )
            .is_err()
        );
        assert!(serde_json::from_value::<NewChatHost>(json!({"instance": "work"})).is_err());
        let target: ChatHostImageTarget =
            serde_json::from_value(json!({"host": "h1", "image": "i1"})).unwrap();
        assert_eq!(target.image, "i1");
    }

    #[test]
    fn records_and_images_stay_out_of_debug_output() {
        let debug = format!("{:?}", host());
        assert!(!debug.contains("secret words"), "{debug}");
        let put = PutChatHostImage {
            host: "h1".into(),
            data: "c2VjcmV0".into(),
        };
        assert!(!format!("{put:?}").contains("c2VjcmV0"));
        let image = ChatHostImage {
            id: "i1".into(),
            media_type: "image/png".into(),
            data: "c2VjcmV0".into(),
        };
        assert!(!format!("{image:?}").contains("c2VjcmV0"));
    }
}
