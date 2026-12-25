//! The summary one computer seals for one phone, as JSON with short keys. Fields marked detail
//! are only there when the phone's notification preferences ask for detail; a missing field
//! means there is none. Reading is lenient: unknown keys are ignored and missing ones take their
//! defaults.

use cm_chat_proto::Provider;
use serde::{Deserialize, Serialize};

/// Everything a phone's Live Activity shows of one computer.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LiveSummary {
    /// [`LIVE_VERSION`](super::LIVE_VERSION).
    pub v: u8,
    /// When the computer wrote it, in Unix seconds.
    pub t: u64,
    /// The computer's name.
    pub n: String,
    pub p: LivePhase,
    /// At most [`MAX_LIVE_ITEMS`](super::MAX_LIVE_ITEMS): what needs the person first, then
    /// goals, then the newest.
    pub i: Vec<LiveItem>,
    /// Items at work that `i` leaves out.
    pub o: u16,
    /// Items done or stopped in this stretch of work.
    pub d: u16,
    /// Detail: the title of the last one done.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub f: Option<String>,
    /// The top thing that needs the person.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub y: Option<LiveNeed>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LivePhase {
    /// Something works or needs the person.
    #[default]
    Run,
    /// Everything stopped.
    Done,
    /// The computer is going to sleep.
    Asleep,
    /// Phone remote control is off here, or the phone may not view.
    Off,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LiveItem {
    pub k: LiveItemKind,
    /// Whose conversation it is, for a phone that tells them apart: left out for Claude, for
    /// 協作, and for a phone not given `codex`.
    #[serde(skip_serializing_if = "Provider::is_claude")]
    pub pv: Provider,
    pub s: LiveItemState,
    /// Detail: a conversation's title as its list has it, or a goal's.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub h: Option<String>,
    /// Detail: a conversation's account.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub w: Option<String>,
    /// When it began working in this stretch, in Unix seconds.
    pub a: u64,
    /// A goal's tasks: needing the person, working, waiting, for 駕駛員, closed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub g: Option<[u32; 5]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub x: Option<LiveStep>,
    /// Where tapping it leads: `c/<account>/<conversation>` or `g/<project>/<goal>`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub r: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LiveItemKind {
    #[default]
    Chat,
    Goal,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LiveItemState {
    #[default]
    Work,
    /// It has needed the person for five seconds.
    You,
}

/// What it does now; the phone words it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LiveStep {
    pub k: LiveStepKind,
    /// Detail: the command, the tool, or a conversation's last line.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub t: Option<String>,
    /// Detail: the member doing it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub m: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LiveStepKind {
    /// A conversation replies.
    #[default]
    Reply,
    /// 駕駛員's turn.
    Lead,
    Starting,
    Thinking,
    Command,
    Tool,
    Retrying,
}

/// The top thing that needs the person, and what its notification lets them answer.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LiveNeed {
    /// The item of `i` it belongs to.
    pub i: u8,
    pub k: LiveNeedKind,
    /// Who asks, for a phone that names them: left out for Claude, for 協作, whose words name the
    /// member, and for a phone not given `codex`.
    #[serde(skip_serializing_if = "Provider::is_claude")]
    pub pv: Provider,
    /// With [`LiveNeedKind::Crew`]: the crew need's code, as a notification's.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub c: Option<u8>,
    /// Detail, 協作: the member's name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub w: Option<String>,
    /// Detail: the tool an approval is for.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tl: Option<String>,
    /// Detail: the command to approve or the first question.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub q: Option<String>,
    /// `q` was cut: the phone adds a mark of its own.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub qc: bool,
    /// How many questions.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub qn: Option<u8>,
    /// [`LIVE_ACT_ALLOW`](super::LIVE_ACT_ALLOW) and [`LIVE_ACT_DENY`](super::LIVE_ACT_DENY).
    #[serde(skip_serializing_if = "is_zero")]
    pub act: u8,
    /// With any `act`: what the answer names.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ans: Option<LiveAnswer>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LiveNeedKind {
    #[default]
    Approval,
    Question,
    Plan,
    Terminal,
    Crew,
}

/// What an answer from the Live Activity names: the card of the notification the phone got.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LiveAnswer {
    /// The account's UUID, lower case with hyphens.
    pub a: String,
    /// The conversation's UUID.
    pub c: String,
    /// The card's id.
    pub k: String,
    /// The notification's collapse tag.
    pub ct: String,
    /// With 允許: the notification's `SeenDigest`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub s: Option<String>,
}

fn is_zero(value: &u8) -> bool {
    *value == 0
}
