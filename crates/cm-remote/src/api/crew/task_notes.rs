//! What the computer's task rows mark (its `model/flags.ts`): versions of one spec, a fork, a
//! review, where its report stands, a hand-in, a quiet stretch, the build queue, a sandbox that
//! holds it back, and a scope that overlaps or was left. All of it `crew2`: an older phone gets
//! none ([`CrewTaskNotes::is_empty`]).

use cm_chat_proto::Timestamp;
use serde::{Deserialize, Serialize};

use super::handin::CrewHandIn;
use super::review::{CrewReportStanding, CrewReview};
use super::steer::CrewVariant;
use super::words::words;

words! {
    /// What a member's question is when Claude Manager asked it, not the member.
    CrewQuestionKind {
        /// A tool waits for permission in its conversation.
        Permission,
        /// A plan waits for approval in its conversation.
        Plan,
        /// Its terminal shows something only a person can answer: at the computer.
        Terminal,
        /// It asks to run a command that is not on the project's list: `crew.approve`.
        Command,
    }

    /// What a stop was, when the computer knows: the phone says it plainly and offers the way
    /// out.
    CrewStopCause {
        /// Another program holds its conversation (the Codex app).
        OpenElsewhere,
        /// The organization's remote managed settings could not be loaded.
        OrgSettings,
        /// Claude Manager keeps as many conversations as it may.
        ChatsFull,
        /// Its conversation is too long to go on.
        ContextFull,
        DiskFull,
        Network,
        SignedOut,
        /// `crew3`: its account's Linux has as many files open in shared folders at once as it
        /// may; cleaning up closed tasks' worktrees or running fewer tasks at once helps.
        OpenFiles,
    }
}

/// The marks of a task row, on the task itself.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewTaskNotes {
    /// One of several tasks given the same spec.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub variant: Option<CrewVariant>,
    /// The task it was forked from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forked_from: Option<String>,
    /// It reviews another task.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review: Option<CrewReview>,
    /// Where its latest report says the work stands.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub standing: Option<CrewReportStanding>,
    /// Handed to the project's merge queue.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hand_in: Option<CrewHandIn>,
    /// With `working`: when it last called a tool (which, the phone is not told).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_tool_at: Option<Timestamp>,
    /// With `working`: when it last put anything out; quiet for 10 minutes is worth a mark.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_output_at: Option<Timestamp>,
    /// Its place in the queue for a build slot; 1 is next.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub build_queue: Option<u32>,
    /// Its program's sandbox lets it write less than it should: it cannot commit.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_restricted: bool,
    /// Path prefixes it is meant to change, relative to the repository; at most
    /// [`MAX_CREW_SCOPE`](crate::api::limits::MAX_CREW_SCOPE) in each of these lists.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scope: Vec<String>,
    /// Tasks not closed whose scope overlaps its.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub overlaps: Vec<String>,
    /// Files it changed outside its scope, relative to the repository.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub outside_scope: Vec<String>,
}

impl CrewTaskNotes {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}
