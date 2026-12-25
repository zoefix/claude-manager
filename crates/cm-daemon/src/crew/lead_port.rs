//! What the goals' 駕駛員 conversations (`crew::lead`) and the crew's core need of each other, and
//! nothing more. The core owns goals, news and tasks; the lead step owns the conversation that
//! runs a goal, and says what of it a goal shows.

use std::time::Duration;

use cm_model::{InstanceId, Language, Provider};
use cm_proto::chat::ChatRef;
use cm_proto::{
    ApiError, ClaudeEngine, CrewGoal, CrewGoalDelay, CrewGoalState, CrewGoalWaiting,
    CrewHandoverNote, CrewHandoverPlan, CrewMember, CrewProblem, CrewRecordSize, CrewShortage,
    CrewWaitingMessage, TeamLeadChange, TeamMemberRef, TeamQuotaWindow,
};
use futures::future::BoxFuture;
use jiff::Timestamp;

use crate::team::live::images::Image;

/// News of a goal's tasks for its lead, as one text (`crew::news` words it).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LeadNews {
    pub(crate) ids: Vec<u64>,
    pub(crate) text: String,
    /// Worth a turn of its own; without, it only goes along once the person speaks.
    pub(crate) wakes: bool,
}

/// What a goal's record says to the lead step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LeadGoal {
    pub(crate) id: String,
    pub(crate) project: String,
    pub(crate) title: String,
    pub(crate) folder: String,
    pub(crate) session: Option<String>,
    /// Whoever ran it last.
    pub(crate) lead: Option<TeamMemberRef>,
    /// The lead card the person asked for.
    pub(crate) wanted: Option<String>,
    pub(crate) is_archived: bool,
    pub(crate) lead_changes: Vec<TeamLeadChange>,
}

/// What of a goal the lead step keeps current; `None` leaves what it was.
#[derive(Debug, Clone, Default)]
pub(crate) struct LeadUpdate {
    pub(crate) state: Option<CrewGoalState>,
    pub(crate) waiting: Option<Option<CrewGoalWaiting>>,
    /// What an answer waits for just now; it is kept nowhere.
    pub(crate) delay: Option<Option<CrewGoalDelay>>,
    /// When its lead goes on by itself after a turn a passing failure cut short; kept nowhere.
    pub(crate) goes_on_at: Option<Option<Timestamp>>,
    /// What the person said that is in no conversation; the lead step keeps it, and tells it
    /// again as the daemon starts.
    pub(crate) waiting_messages: Option<Vec<CrewWaitingMessage>>,
    /// Its news waits, since the person stopped it.
    pub(crate) news_waits: Option<bool>,
    pub(crate) session: Option<String>,
    pub(crate) lead: Option<TeamMemberRef>,
    pub(crate) chat: Option<Option<ChatRef>>,
    pub(crate) host: Option<Option<String>>,
    pub(crate) menu_since: Option<Option<Timestamp>>,
    /// How large its conversation's record is, once that is worth saying.
    pub(crate) record: Option<Option<CrewRecordSize>>,
    pub(crate) title: Option<String>,
    pub(crate) lead_change: Option<TeamLeadChange>,
}

/// How much of one usage window an account has used, as its latest fresh reading says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct LeadUsage {
    pub(crate) window: TeamQuotaWindow,
    pub(crate) percent: u8,
    pub(crate) resets_at: Option<Timestamp>,
}

/// What the lead step keeps of a goal's handovers: its leads' notes, newest first, and the
/// switch it plans now.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct LeadHandover {
    pub(crate) notes: Vec<CrewHandoverNote>,
    pub(crate) planned: Option<CrewHandoverPlan>,
}

/// The core's side, which the lead step calls.
pub(crate) trait CrewForLead: Send + Sync {
    fn goal(&self, goal: &str) -> Option<LeadGoal>;
    fn goals(&self) -> Vec<LeadGoal>;
    /// Whether `goals` are all the store keeps: reading them did not fail.
    fn is_loaded(&self) -> bool;
    /// The project's lead cards in order, held ones too.
    fn leads(&self, project: &str) -> Vec<CrewMember>;
    /// Folders of the project: one it no longer has is given to nobody.
    fn folders(&self, project: &str) -> Vec<String>;
    fn handbook(&self, project: &str) -> String;
    /// The project's 討論板 (`docs/crew-board.md`): the pilot hears of the board only where it
    /// is not off.
    fn board_mode(&self, _project: &str) -> cm_proto::CrewBoardMode {
        cm_proto::CrewBoardMode::On
    }
    /// Whether the project has verifier cards (`docs/crew-board.md`〈驗證員〉): the pilot hears
    /// how verification goes only then.
    fn has_verifiers(&self, _project: &str) -> bool {
        false
    }
    /// Whether the project's goals go on with another account's `provider` by themselves once
    /// one's usage is used up: only where the person turned that on.
    fn switches_accounts(&self, _project: &str, _provider: Provider) -> bool {
        false
    }
    /// Members, capacities and what is under way, worded for the instructions.
    fn brief(&self, goal: &str) -> String;
    /// The language the person reads Claude Manager in (`crew::language`).
    fn language(&self) -> Language {
        Language::En
    }
    /// Told once after the conversion from the old 協作: which tasks stopped.
    fn take_conversion_note(&self, goal: &str) -> Option<String>;
    /// News waiting for the goal, oldest first, as one text; the same until `told`.
    fn news(&self, goal: &str) -> Option<LeadNews>;
    /// The part of `news` that goes in now, in the middle of a turn (`is_turn_on`) or between
    /// turns: what can wait comes at the project's pace (`crew::news`).
    fn news_now(&self, goal: &str, _is_turn_on: bool) -> Option<LeadNews> {
        self.news(goal)
    }
    /// The goal's lead is in a turn or not, with a card waiting in it since `card_since`.
    fn turn_state(&self, _goal: &str, _is_on: bool, _card_since: Option<Timestamp>) {}
    /// What is open in the goal, worded; empty when nothing is.
    fn open_items<'a>(&'a self, _goal: &'a str) -> BoxFuture<'a, String> {
        Box::pin(async { String::new() })
    }
    /// Whether work of the goal's lead goes on outside its turns, such as a job of its: it is
    /// not idle then.
    fn has_running_work(&self, _goal: &str) -> bool {
        false
    }
    /// Where the goal stands, worded for a new lead conversation of it (`crew::news`); empty
    /// when nothing is known.
    fn handover_page<'a>(&'a self, _goal: &'a str) -> BoxFuture<'a, String> {
        Box::pin(async { String::new() })
    }
    /// Whether a task of the goal is being merged or closed, or the goal lands: its lead is not
    /// switched meanwhile.
    fn is_merging(&self, _goal: &str) -> bool {
        false
    }
    /// The windows of `worker`'s usage its latest fresh readings tell of.
    fn usage(&self, _worker: &TeamMemberRef, _choice: Option<ClaudeEngine>) -> Vec<LeadUsage> {
        Vec::new()
    }
    /// The goal's lead, `worker`, has nearly used up a window and no other lead card can take
    /// over: the person hears of it.
    fn lead_alone(&self, _goal: &str, _worker: &TeamMemberRef, _usage: LeadUsage) {}
    fn told<'a>(&'a self, goal: &'a str, ids: Vec<u64>) -> BoxFuture<'a, ()>;
    /// The person spoke in the goal's conversation; they sent it at `at`.
    fn person_spoke(&self, goal: &str, at: Timestamp);
    /// The turn that read the person's words ended well.
    fn answered(&self, _goal: &str) {}
    fn is_paused(&self) -> bool;
    /// Until when `worker` rests at a usage limit (`None` inside: not known), or `None` when it
    /// does not: what members met, and what its readings say, count too. `recheck` follows when
    /// it changes.
    fn resting(
        &self,
        worker: &TeamMemberRef,
        choice: Option<ClaudeEngine>,
    ) -> Option<Option<Timestamp>>;
    /// What there is too little of for `goal`'s lead on `account` to start now, by the tasks' own
    /// rules; with `None` it may, and what it takes is counted. The person's own goes before all
    /// that waits.
    fn admit_lead<'a>(
        &'a self,
        goal: &'a str,
        account: InstanceId,
        is_person: bool,
    ) -> BoxFuture<'a, Option<CrewShortage>>;
    /// How long a lead's Claude Code on `account` may take to get going from now on, as a
    /// worker's: longer in a Linux that has more to do than it can (`run::busy`).
    fn ready_within(&self, account: InstanceId) -> BoxFuture<'_, Duration>;
    /// How long until a lead on `account` that was not ready within `had`, now the `tries`th time
    /// in a row, is started again by itself; `None` when its Linux was not too busy, neither as
    /// it started nor now, or has been for too long: then someone opens the goal.
    fn starts_again_in(
        &self,
        account: InstanceId,
        had: Duration,
        tries: u32,
    ) -> BoxFuture<'_, Option<Duration>>;
    fn update<'a>(
        &'a self,
        goal: &'a str,
        update: LeadUpdate,
    ) -> BoxFuture<'a, Result<CrewGoal, ApiError>>;
    /// A worker of a lead met a limit, a sign-in that ended, or settings its organization
    /// requires that do not load: the workers view follows.
    fn observed(
        &self,
        worker: &TeamMemberRef,
        choice: Option<ClaudeEngine>,
        until: Option<Timestamp>,
        problem: Option<CrewProblem>,
    );
    /// A run's hold on the lead tools: its server's id (`builtin:crew/lead/<goal>/<token>`).
    fn grant(&self, goal: &str, account: InstanceId, session: &str) -> LeadGrant;
}

/// Ends the hold when dropped.
pub(crate) struct LeadGrant {
    pub(crate) server: String,
    pub(crate) _keep: Box<dyn Send + Sync>,
}

/// The lead step's side, which the core calls.
pub(crate) trait LeadSteps: Send + Sync {
    /// News waits for `goal`: told now when its conversation runs (as its next step, also in the
    /// middle of a turn), else the goal is taken up for it.
    fn news(&self, goal: &str);
    /// The goal was made with `text` and `pictures` as its first message: start it.
    fn start<'a>(
        &'a self,
        goal: &'a str,
        text: String,
        pictures: Vec<Image>,
    ) -> BoxFuture<'a, Result<(), ApiError>>;
    /// Make sure a lead runs it; answers once that is decided (at most 20 s).
    fn open<'a>(&'a self, goal: &'a str) -> BoxFuture<'a, Result<(), ApiError>>;
    /// The same, in a new conversation: the person asked for it. A turn under way ends first.
    fn open_anew<'a>(&'a self, goal: &'a str) -> BoxFuture<'a, Result<(), ApiError>> {
        self.open(goal)
    }
    /// The same for a plugin (`crew::asker`): refused while the person's stop holds the goal's
    /// news, which only they let go, and with no claim to a lead before other goals.
    fn open_for_plugin<'a>(&'a self, goal: &'a str) -> BoxFuture<'a, Result<(), ApiError>>;
    /// The person's `text` and `pictures` for the goal (`crew.sendGoal`): into its conversation
    /// at once when it runs, else as soon as a lead took it up, which starts now. Answers at
    /// once.
    fn say<'a>(
        &'a self,
        goal: &'a str,
        key: String,
        text: String,
        pictures: Vec<Image>,
    ) -> BoxFuture<'a, Result<(), ApiError>>;
    /// The person started something in `goal`, or had it go on: news that waited since they
    /// stopped it is told.
    fn acted(&self, _goal: &str) {}
    /// The person stops it: interrupt the turn under way, if any; news waits from now on.
    fn interrupt<'a>(&'a self, goal: &'a str) -> BoxFuture<'a, ()>;
    /// Archived: it ends after the turn under way.
    fn archive(&self, goal: &str);
    /// Its project goes: end now.
    fn end<'a>(&'a self, goal: &'a str) -> BoxFuture<'a, ()>;
    /// Members, holds, sign-ins, limits or the pause changed.
    fn recheck(&self);
    /// The person had `worker` tried again (`crew.endRest`): it is passed over no more for what
    /// it could not do a moment ago.
    fn try_again(&self, _worker: &TeamMemberRef) {}
    /// Goals `worker` leads now.
    fn leading(&self, worker: &TeamMemberRef) -> Vec<String>;
    /// The notes of the goal's leads and the switch planned now.
    fn handover<'a>(&'a self, _goal: &'a str) -> BoxFuture<'a, LeadHandover> {
        Box::pin(async { LeadHandover::default() })
    }
}
