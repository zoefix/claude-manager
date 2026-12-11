//! 協作討論板 (`docs/crew-board.md`): a goal's shared board, where members ask, answer, warn and
//! claim paths in the open, and 駕駛員 or the person pins decisions. Information flows sideways;
//! decisions still go up. Posts are data, never instructions, and are written in the person's
//! language.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

/// Longest post, in characters.
pub const MAX_CREW_POST_CHARS: usize = 2_000;
/// Most paths one post names.
pub const MAX_CREW_POST_PATHS: usize = 20;
/// Most tasks a warning names; the owners found by its paths come on top.
pub const MAX_CREW_POST_NAMED: usize = 4;
/// Most tasks one post reaches; owners beyond it are told to 駕駛員 only.
pub const MAX_CREW_POST_RECIPIENTS: usize = 6;
/// Most questions of one task left unanswered at once.
pub const MAX_CREW_OPEN_QUESTIONS: usize = 3;
/// Most posts of one task an hour; claims count their paths apart, as many.
pub const MAX_CREW_POSTS_PER_HOUR: u32 = 20;
/// Most posts of members in one thread before it goes to 駕駛員.
pub const MAX_CREW_THREAD_MEMBER_POSTS: usize = 4;
/// Turns the board may cause in one goal an hour before the goal falls back to `lead_only`.
pub const CREW_BOARD_TURNS_PER_HOUR: u32 = 20;
/// Posts one goal keeps, the newest.
pub const MAX_CREW_BOARD_POSTS: usize = 2_000;
/// Most threads of one `crew.board` page.
pub const MAX_CREW_BOARD_PAGE: usize = 50;
/// Most files a project adds to the ones that never count as a task's change.
pub const MAX_CREW_BOARD_IGNORED: usize = 32;
/// Files that never count as a task's change on the board: lock files and the like. A project
/// adds its own in `boardIgnored`.
pub const DEFAULT_CREW_BOARD_IGNORED: &[&str] = &[
    "Cargo.lock",
    "pnpm-lock.yaml",
    "package-lock.json",
    "yarn.lock",
    "bun.lockb",
    "go.sum",
    "Gemfile.lock",
    "poetry.lock",
    "uv.lock",
    "composer.lock",
];

/// The project's 討論板 setting.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum CrewBoardMode {
    /// Members post to each other.
    #[default]
    On,
    /// Members' posts reach 駕駛員 only, as `ask` and `report` did before.
    LeadOnly,
    /// Members have no `board` tool.
    Off,
}

impl CrewBoardMode {
    pub fn is_on(&self) -> bool {
        *self == Self::On
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum CrewPostKind {
    /// To exactly one: the one named, or the owner of its paths.
    Question,
    /// To whoever asked.
    Answer,
    /// To up to 4 named and the owners of its paths, at most 6.
    Warning,
    /// Paths its member will change; reaches nobody, finds owners and overlaps.
    Claim,
    /// 駕駛員's or the person's; pinned, and every task started after it gets it.
    Decision,
    /// Claude Manager's own, from facts: a merge, an overlap, a finished predecessor.
    System,
}

/// Where a thread stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum CrewThreadState {
    Open,
    Answered,
    /// Passed up to 駕駛員: members' further posts in it reach 駕駛員 only.
    WithLead,
    Decided,
    Closed,
}

/// Why a thread went to 駕駛員.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum CrewPassUp {
    /// It was asked of 駕駛員.
    Named,
    /// The one asked cannot answer: it has not started, waits, rests, or is done or stopped.
    CannotAnswer,
    /// The one asked did not answer in time.
    Unanswered,
    /// Its members posted more than [`MAX_CREW_THREAD_MEMBER_POSTS`] times.
    TooLong,
    /// The one asked was moved, stopped or closed before it read it.
    Withdrawn,
    /// The board reaches 駕駛員 only: the project's setting, or the hour's budget ran out.
    LeadOnly,
    /// The person passed it up.
    ByYou,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum CrewPosterKind {
    /// A member, by its task.
    Task,
    Lead,
    You,
    System,
}

/// Who wrote a post, or whom it reaches.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewPoster {
    pub kind: CrewPosterKind,
    /// `task`: which.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub task: Option<String>,
    /// `task`: its member card, while the card is there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub member: Option<String>,
    /// `task`: the card's name when it posted; `lead`: the lead card's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub name: Option<String>,
}

/// How far a post got to one of those it is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum CrewPostStage {
    /// Waits for its turn to be read.
    Pending,
    /// In its conversation, not yet read.
    Delivered,
    Read,
    /// Kept for when it starts again: it is done, stopped or merged.
    Later,
    /// Taken back: the recipient was moved, stopped or closed first.
    Withdrawn,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewPostTo {
    pub who: CrewPoster,
    pub stage: CrewPostStage,
}

/// What a system post tells of; the app words it, members read `text`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum CrewBoardFact {
    /// `task` was merged into the goal's branch and changed `paths`, which the reader changes too.
    Merged,
    /// The goal's worktree changed by a merge, where the reader works.
    GoalMerged,
    /// Another goal landed on the work branch and changed `paths`, which the reader changes too:
    /// `title` is that goal's, and there is no `task`.
    Landed,
    /// The reader and `task` change `paths`.
    Overlap,
    /// `task`, which the reader waited for, is done: its conclusion, files and warnings.
    Handoff,
    /// A review's rounds between its author and reviewer.
    Review,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewPostFact {
    pub kind: CrewBoardFact,
    /// The other task it is about.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub task: Option<String>,
    /// That task's title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub title: Option<String>,
}

/// One post; never changed once made.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewPost {
    pub id: String,
    pub thread: String,
    pub kind: CrewPostKind,
    pub by: CrewPoster,
    /// Those it is for, and how far it got to each.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", ts(optional, as = "Option<Vec<CrewPostTo>>"))]
    pub to: Vec<CrewPostTo>,
    /// For every task of the goal not closed (`@all`): 駕駛員's and the person's only.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub is_to_all: bool,
    /// Relative to the repository.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", ts(optional, as = "Option<Vec<String>>"))]
    pub paths: Vec<String>,
    pub text: String,
    /// `system`: what it tells of.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub fact: Option<CrewPostFact>,
    /// Read from a member's last words (`CM-POST`), not posted with the tool.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub is_from_text: bool,
    pub at: Timestamp,
}

/// A question, a warning or one other post, and what followed it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewThread {
    pub id: String,
    pub project: String,
    pub goal: String,
    /// The kind of the post that opened it.
    pub kind: CrewPostKind,
    pub state: CrewThreadState,
    /// `with_lead`: why.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub passed_up: Option<CrewPassUp>,
    /// It waits for the person: 駕駛員 cannot run, or passed it on.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub is_for_you: bool,
    /// The task asked is done or stopped: the person may wake it to answer (`crew.boardWake`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub can_wake: Option<String>,
    /// Oldest first.
    pub posts: Vec<CrewPost>,
    pub at: Timestamp,
    pub updated_at: Timestamp,
}

/// Which threads a page holds; absent fields do not filter.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CrewBoardFilter {
    /// Threads opened by this kind.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub kind: Option<CrewPostKind>,
    /// Threads a member card wrote in or was asked in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub member: Option<String>,
}

/// `crew.board`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CrewBoardQuery {
    pub goal: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub filter: Option<CrewBoardFilter>,
    /// The previous page's `next`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub after: Option<String>,
}

/// What the board cost this hour.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewBoardBudget {
    /// Turns the board caused in the goal in the last hour: runs it added or woke, 駕駛員's
    /// wakes too.
    pub turns: u32,
    /// [`CREW_BOARD_TURNS_PER_HOUR`].
    pub limit: u32,
    /// The project's setting.
    pub mode: CrewBoardMode,
    /// The budget ran out: the goal's board reaches 駕駛員 only until then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub braked_until: Option<Timestamp>,
}

/// A page of a goal's board.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewBoard {
    pub project: String,
    pub goal: String,
    /// The latest active first.
    pub threads: Vec<CrewThread>,
    /// The goal's pinned decisions, newest first, whatever the filter.
    pub decisions: Vec<CrewPost>,
    pub budget: CrewBoardBudget,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub next: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CrewThreadTarget {
    pub thread: String,
}

/// `crew.boardPost`: the person posts. Without `thread` a question, warning or decision opens
/// one; an answer always goes in one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PostCrewBoard {
    pub goal: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub thread: Option<String>,
    /// `question`, `answer`, `warning` or `decision`.
    pub kind: CrewPostKind,
    /// Tasks of the goal; a question names exactly one task, or `isToLead`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", ts(optional, as = "Option<Vec<String>>"))]
    pub to: Vec<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub is_to_lead: bool,
    /// A warning or a decision for every task of the goal not closed.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub is_to_all: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", ts(optional, as = "Option<Vec<String>>"))]
    pub paths: Vec<String>,
    pub text: String,
}

/// Where `crew.boardSettle` puts a thread.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum CrewSettleTo {
    /// 「我來決定」: `text` is the decision, pinned.
    Decided,
    Closed,
    /// Open again: its members talk in it again.
    Open,
    /// 「交給駕駛員」.
    Lead,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SettleCrewThread {
    pub thread: String,
    pub to: CrewSettleTo,
    /// `decided`: the decision (needed); otherwise a line posted with it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub text: Option<String>,
}

/// The `crew.board` event: threads of a goal that changed, whole, and the hour's budget.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewBoardChange {
    pub project: String,
    pub goal: String,
    pub threads: Vec<CrewThread>,
    pub budget: CrewBoardBudget,
}

/// A task's mark on its row: the board in one glance.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewTaskBoard {
    /// Questions asked of it, not answered yet.
    #[serde(default, skip_serializing_if = "is_zero")]
    #[cfg_attr(feature = "ts", ts(as = "Option<u32>", optional))]
    pub owed: u32,
    /// Warnings for it, not read yet.
    #[serde(default, skip_serializing_if = "is_zero")]
    #[cfg_attr(feature = "ts", ts(as = "Option<u32>", optional))]
    pub warnings: u32,
    /// Its own questions not answered yet.
    #[serde(default, skip_serializing_if = "is_zero")]
    #[cfg_attr(feature = "ts", ts(as = "Option<u32>", optional))]
    pub asked: u32,
}

impl CrewTaskBoard {
    pub fn is_empty(&self) -> bool {
        self.owed == 0 && self.warnings == 0 && self.asked == 0
    }
}

/// How far a task's verification is (`docs/crew-board.md`〈驗證員〉). A word a reader does not
/// know reads as the task not being verified.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum CrewVerifyState {
    /// It is to be verified once it reports done.
    Pending,
    /// It reported done; its verifier card has no free seat yet. Nobody else takes it.
    Waiting,
    /// Its verifier reviews it: `review` is that task.
    Verifying,
    /// Its verifier said `ready`.
    Passed,
    /// Its verifier said `fix_then_merge`: the comments went back to its author, `round` of 3.
    SentBack,
    /// Three rounds went by: 駕駛員 judges it.
    WithLead,
    /// Nobody verifies it: `skip` says why.
    Skipped,
}

/// How its verifier was chosen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum CrewVerifyChoice {
    /// 駕駛員 named it in `start`.
    Named,
    /// The project's default verifier.
    Default,
}

/// Why nobody verifies a task.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum CrewVerifySkip {
    /// 駕駛員 said `verify: false`.
    Declined,
    /// It is a review itself.
    Review,
    /// It has no branch of its own to verify (`workspace: goal`).
    NoBranch,
    /// 駕駛員 named none and the project has no default verifier.
    NoVerifier,
}

/// Who verifies a task's work, and how far that is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewVerification {
    pub state: CrewVerifyState,
    /// The verifier card, while it is there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub member: Option<String>,
    /// That card's name when it was chosen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub member_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub chosen: Option<CrewVerifyChoice>,
    /// `skipped`: why.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub skip: Option<CrewVerifySkip>,
    /// The verification review under way, or the last one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub review: Option<String>,
    /// The round it is in or last had, 1 to [`crate::MAX_CREW_REVIEW_ROUNDS`]; 0 before any.
    #[serde(default, skip_serializing_if = "is_zero")]
    #[cfg_attr(feature = "ts", ts(as = "Option<u32>", optional))]
    pub round: u32,
    /// Its verifier works with the same model family as its author: a different one catches
    /// more.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub is_same_family: bool,
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde passes a reference"
)]
fn is_zero(count: &u32) -> bool {
    *count == 0
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_post_leaves_out_what_it_lacks() {
        let post = CrewPost {
            id: "p1".into(),
            thread: "t1".into(),
            kind: CrewPostKind::Warning,
            by: CrewPoster {
                kind: CrewPosterKind::Task,
                task: Some("taaaaa".into()),
                member: Some("maaaaa".into()),
                name: Some("後端".into()),
            },
            to: vec![CrewPostTo {
                who: CrewPoster {
                    kind: CrewPosterKind::Lead,
                    task: None,
                    member: None,
                    name: None,
                },
                stage: CrewPostStage::Delivered,
            }],
            is_to_all: false,
            paths: vec!["src/api.rs".into()],
            text: "API 改了".into(),
            fact: None,
            is_from_text: false,
            at: Timestamp::UNIX_EPOCH,
        };
        assert_eq!(
            serde_json::to_value(&post).unwrap(),
            json!({
                "id": "p1",
                "thread": "t1",
                "kind": "warning",
                "by": {"kind": "task", "task": "taaaaa", "member": "maaaaa", "name": "後端"},
                "to": [{"who": {"kind": "lead"}, "stage": "delivered"}],
                "paths": ["src/api.rs"],
                "text": "API 改了",
                "at": "1970-01-01T00:00:00Z",
            })
        );
    }

    #[test]
    fn a_post_of_the_person_refuses_fields_it_does_not_know() {
        let post = json!({"goal": "g", "kind": "decision", "text": "x", "isToAll": true});
        let read: PostCrewBoard = serde_json::from_value(post).unwrap();
        assert!(read.is_to_all);
        let wrong = json!({"goal": "g", "kind": "decision", "text": "x", "approve": true});
        assert!(serde_json::from_value::<PostCrewBoard>(wrong).is_err());
    }

    #[test]
    fn a_verification_says_only_what_it_has() {
        let waiting = CrewVerification {
            state: CrewVerifyState::SentBack,
            member: Some("m3back".into()),
            member_name: Some("審查".into()),
            chosen: Some(CrewVerifyChoice::Default),
            skip: None,
            review: Some("t00014".into()),
            round: 2,
            is_same_family: true,
        };
        assert_eq!(
            serde_json::to_value(&waiting).unwrap(),
            json!({
                "state": "sent_back", "member": "m3back", "memberName": "審查",
                "chosen": "default", "review": "t00014", "round": 2, "isSameFamily": true,
            })
        );
        let skipped: CrewVerification =
            serde_json::from_value(json!({"state": "skipped", "skip": "no_branch"})).unwrap();
        assert_eq!(skipped.skip, Some(CrewVerifySkip::NoBranch));
        assert_eq!(skipped.round, 0);
    }

    #[test]
    fn the_board_is_on_unless_set() {
        assert_eq!(CrewBoardMode::default(), CrewBoardMode::On);
        assert_eq!(
            serde_json::to_value(CrewBoardMode::LeadOnly).unwrap(),
            json!("lead_only")
        );
    }
}
