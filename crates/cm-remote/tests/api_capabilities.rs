//! The table of what a phone may ask, row by row: every method, and every action, answer and
//! mode one of its requests may carry. A row that needs switches goes through with exactly
//! those and is refused with `notAllowed` for each one missing, before the computer hears of it;
//! a row no phone may ask is refused the same way whatever its switches. Each kind is named in
//! an exhaustive match, so a method, action, answer or mode added later does not build until it
//! has rows here. Sending and answering need view as well, and full access is needed only where
//! Claude would run commands without asking (`acceptEdits` is not such a mode), or where the
//! conversation changes beyond a message: a slash command, the effort and the other settings, a
//! copy of it, a worktree, a sub-session started. A row that needs what `computer.get` gives a
//! phone of this version runs after one, and is refused without it.
#![allow(clippy::unwrap_used)]

mod api_support;

use std::collections::BTreeSet;
use std::time::Instant;

use api_support::{FakeComputer, INSTANCE, chat, chat_json, sound_requests};
use cm_chat_proto::{CardAnswer, ChatAction, ChatCommand, PermissionModeId, PlanDecision};
use cm_remote::api::{
    ApiError, ApiRequest, ApiResponse, Dispatcher, Method, PhoneCapabilities, PhoneCapability,
    RateLimits, check_in_mode, check_start_mode, mode_needs_full_access,
};
use cm_remote::{Request, RequestId};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};
use zeroize::Zeroizing;

use PhoneCapability::{Answer, ChatTerminal, FullAccess, Send, StartStop, View};

const VIEW_SEND: &[PhoneCapability] = &[View, Send];
const START_STOP: &[PhoneCapability] = &[View, Send, StartStop];
const VIEW_ANSWER: &[PhoneCapability] = &[View, Answer];
const SEND_ANSWER: &[PhoneCapability] = &[View, Send, Answer];
const SEND_ANSWER_FULL: &[PhoneCapability] = &[View, Send, Answer, FullAccess];
const ANSWER_FULL: &[PhoneCapability] = &[View, Answer, FullAccess];
const TERMINAL: &[PhoneCapability] = &[View, Send, Answer, FullAccess, ChatTerminal];

#[derive(Debug, Clone)]
enum Expect {
    /// Goes through with these switches and reaches the computer's `call`, or only the
    /// dispatcher when `None`.
    Needs(&'static [PhoneCapability], Option<&'static str>),
    /// No phone may ask it: refused with this error.
    Refused(ApiError),
}

#[derive(Debug, Clone)]
struct Row {
    name: String,
    method: Method,
    body: Value,
    /// Sent first with every switch, so that the request has something to act on.
    setup: Vec<(Method, Value)>,
    /// Sent after a `computer.get` of a phone of this version, which is given all it asks.
    is_given: bool,
    expect: Expect,
}

fn row(name: impl Into<String>, method: Method, body: Value, expect: Expect) -> Row {
    Row {
        name: name.into(),
        method,
        body,
        setup: Vec::new(),
        is_given: false,
        expect,
    }
}

/// `row`, sent after `computer.get` gave the phone all it asked for.
fn given(name: impl Into<String>, method: Method, body: Value, expect: Expect) -> Row {
    Row {
        is_given: true,
        ..row(name, method, body, expect)
    }
}

/// The same request without what `computer.get` gives, refused for `what`.
fn not_given(row: &Row, what: &str) -> Row {
    Row {
        name: format!("{} not given", row.name),
        is_given: false,
        expect: refused_because(what),
        ..row.clone()
    }
}

fn refused_because(what: &str) -> Expect {
    Expect::Refused(ApiError::Unsupported {
        what: what.to_owned(),
    })
}

fn invalid(field: &str) -> Expect {
    Expect::Refused(ApiError::Invalid {
        field: field.to_owned(),
    })
}

fn sound(method: Method) -> Value {
    let request = sound_requests()
        .into_iter()
        .find(|request| request.method() == method)
        .unwrap();
    serde_json::from_slice(&request.encode().unwrap()).unwrap()
}

fn with(mut body: Value, extra: Value) -> Value {
    for (key, value) in extra.as_object().unwrap() {
        body[key] = value.clone();
    }
    body
}

// --- the kinds, each named once in an exhaustive match ---------------------------------------

const ACTIONS: [&str; 8] = [
    "send",
    "stop",
    "answer",
    "setMode",
    "setModel",
    "setEffort",
    "unqueue",
    "retry",
];

fn action_name(action: &ChatAction) -> &'static str {
    match action {
        ChatAction::Send { .. } => "send",
        ChatAction::Stop => "stop",
        ChatAction::Answer { .. } => "answer",
        ChatAction::SetMode { .. } => "setMode",
        ChatAction::SetModel { .. } => "setModel",
        ChatAction::SetEffort { .. } => "setEffort",
        ChatAction::Unqueue { .. } => "unqueue",
        ChatAction::Retry => "retry",
    }
}

const ANSWERS: [&str; 6] = [
    "permission",
    "question",
    "plan",
    "subSession",
    "terminal",
    "unknown",
];

fn answer_name(answer: &CardAnswer) -> &'static str {
    match answer {
        CardAnswer::Permission { .. } => "permission",
        CardAnswer::Question { .. } => "question",
        CardAnswer::Plan { decision } => match decision {
            PlanDecision::Approve { .. } | PlanDecision::KeepPlanning { .. } => "plan",
            PlanDecision::Unknown => "unknown",
        },
        CardAnswer::SubSession { .. } => "subSession",
        CardAnswer::Terminal => "terminal",
        CardAnswer::Unknown => "unknown",
    }
}

const MODES: [PermissionModeId; 7] = [
    PermissionModeId::Default,
    PermissionModeId::AcceptEdits,
    PermissionModeId::Plan,
    PermissionModeId::Auto,
    PermissionModeId::Bypass,
    PermissionModeId::DontAsk,
    PermissionModeId::Unknown,
];

/// How a phone writes the mode; an unknown one as a phone of a newer version might.
fn mode_json(mode: PermissionModeId) -> &'static str {
    match mode {
        PermissionModeId::Default => "default",
        PermissionModeId::AcceptEdits => "acceptEdits",
        PermissionModeId::Plan => "plan",
        PermissionModeId::Auto => "auto",
        PermissionModeId::Bypass => "bypass",
        PermissionModeId::DontAsk => "dontAsk",
        PermissionModeId::Unknown => "somethingNewer",
    }
}

// --- the rows --------------------------------------------------------------------------------

/// A mode in each place one goes: switching to it, then with `confirmDangerous`; approving a
/// plan into it; starting in it, then with `confirmDangerous`. In default, plan and
/// acceptEdits Claude asks before it runs a command other than a file change; acceptEdits
/// changes files unasked, the project's settings and hooks among them, so it needs the switch to
/// answer too; the others need full access and the switch to answer, since no permission request
/// is left to answer there, and bypass a confirmation besides. In dontAsk what default asks about
/// is refused: a conversation may start in it, and nothing goes over to it.
fn mode_row(mode: PermissionModeId) -> [Expect; 5] {
    let sends = Expect::Needs(VIEW_SEND, Some("command"));
    let answers = Expect::Needs(VIEW_ANSWER, Some("command"));
    let starts = Expect::Needs(VIEW_SEND, Some("start"));
    let sends_answering = Expect::Needs(SEND_ANSWER, Some("command"));
    let starts_answering = Expect::Needs(SEND_ANSWER, Some("start"));
    let sends_full = Expect::Needs(SEND_ANSWER_FULL, Some("command"));
    let starts_full = Expect::Needs(SEND_ANSWER_FULL, Some("start"));
    let unconfirmed = invalid("confirmDangerous");
    match mode {
        PermissionModeId::Default | PermissionModeId::Plan => {
            [sends.clone(), sends, answers, starts.clone(), starts]
        }
        PermissionModeId::AcceptEdits => [
            sends_answering.clone(),
            sends_answering,
            answers,
            starts_answering.clone(),
            starts_answering,
        ],
        PermissionModeId::Auto => [
            sends_full.clone(),
            sends_full,
            Expect::Needs(ANSWER_FULL, Some("command")),
            starts_full.clone(),
            starts_full,
        ],
        // Full access is never chosen on the way out of a plan: it has no confirmation there.
        PermissionModeId::Bypass => [
            unconfirmed.clone(),
            sends_full,
            unconfirmed.clone(),
            unconfirmed,
            starts_full,
        ],
        PermissionModeId::DontAsk => [
            refused_because("mode"),
            refused_because("mode"),
            refused_because("answer.then"),
            starts.clone(),
            starts,
        ],
        PermissionModeId::Unknown => [
            refused_because("mode"),
            refused_because("mode"),
            refused_because("answer.then"),
            refused_because("mode"),
            refused_because("mode"),
        ],
    }
}

fn rows(method: Method) -> Vec<Row> {
    let one = |needs: &'static [PhoneCapability], call: Option<&'static str>| {
        vec![row(
            method.name(),
            method,
            sound(method),
            Expect::Needs(needs, call),
        )]
    };
    match method {
        Method::GetComputer => one(&[], Some("describe")),
        Method::WatchComputer => one(&[View], Some("watch")),
        Method::StartAccount => one(START_STOP, Some("startAccount")),
        Method::ListFolders => one(VIEW_SEND, Some("folders")),
        Method::ListChats => one(&[View], Some("list")),
        Method::OpenChat => one(&[View], Some("open")),
        Method::CloseChat => one(&[], Some("close")),
        Method::ChatItems => one(&[View], Some("items")),
        Method::ItemText => one(&[View], Some("itemText")),
        Method::ChatImage => one(&[View], Some("image")),
        Method::Command => command_rows(),
        Method::StartChat => start_rows(),
        Method::BeginImage => one(VIEW_SEND, Some("beginImage")),
        Method::ImagePart => {
            let mut rows = one(VIEW_SEND, None);
            rows[0].setup = vec![(Method::BeginImage, sound(Method::BeginImage))];
            rows
        }
        Method::FinishImage => {
            let mut rows = one(VIEW_SEND, Some("addImage"));
            let mut whole = sound(Method::BeginImage);
            whole["bytes"] = json!(8);
            rows[0].setup = vec![
                (Method::BeginImage, whole),
                (Method::ImagePart, sound(Method::ImagePart)),
            ];
            rows
        }
        Method::CancelImage => one(&[], None),
        Method::SetVisible => vec![
            row(
                "viewer.visible a conversation",
                method,
                json!({ "chat": chat_json() }),
                Expect::Needs(&[View], Some("visible")),
            ),
            row(
                "viewer.visible a goal",
                method,
                json!({ "goal": "o1a2b3" }),
                Expect::Needs(&[View], Some("visible")),
            ),
            row(
                "viewer.visible a task",
                method,
                json!({ "task": "t4k2az" }),
                Expect::Needs(&[View], Some("visible")),
            ),
            row(
                "viewer.visible none",
                method,
                json!({}),
                Expect::Needs(&[], Some("visible")),
            ),
        ],
        Method::SetNotifications => one(&[], Some("prefs")),
        Method::Forget => one(&[], Some("forget")),
        Method::AccountOptions => one(VIEW_SEND, Some("accountOptions")),
        Method::MarkSeen => one(&[View], Some("seen")),
        Method::AccountsOverview => one(&[View], Some("overview")),
        Method::WatchAccounts => one(&[View], Some("watchAccounts")),
        Method::UnwatchAccounts => one(&[], Some("unwatchAccounts")),
        Method::AccountDetail => one(&[View], Some("detail")),
        Method::StopAccount => one(START_STOP, Some("stopAccount")),
        Method::AccountAvatar => one(&[View], Some("avatar")),
        // Whatever mode it went on in, the computer decides, falling back to `default`.
        Method::ResumeChat => {
            let slash = with(sound(method), json!({ "text": "/compact" }));
            let given_slash = given(
                "chat.resume with a slash command",
                method,
                slash,
                Expect::Needs(SEND_ANSWER_FULL, Some("resume")),
            );
            let mut rows = one(VIEW_SEND, Some("resume"));
            rows.push(not_given(&given_slash, "slashCommand"));
            rows.push(given_slash);
            rows
        }
        Method::CrewOverview
        | Method::CrewGoals
        | Method::CrewGoal
        | Method::CrewTasks
        | Method::CrewTaskDetail
        | Method::CrewTaskText
        | Method::CrewTranscript
        | Method::CrewHandbook
        | Method::CrewMemberImage
        | Method::CrewHostUsage
        | Method::CrewLineups => one(&[View], Some("crew")),
        Method::WatchCrew => one(&[View], Some("watchCrew")),
        Method::UnwatchCrew => one(&[], Some("unwatchCrew")),
        Method::FollowCrewTask => one(&[View], Some("followTask")),
        Method::UnfollowCrewTask => one(&[], Some("unfollowTask")),
        Method::CrewFolders
        | Method::CrewChoices
        | Method::StopCrewTask
        | Method::StopCrewGoal
        | Method::PauseCrew => one(VIEW_SEND, Some("crew")),
        Method::HoldCrewMember => {
            let mut goes_on = sound(method);
            goes_on["isHeld"] = json!(false);
            vec![
                row(
                    "crew.holdMember",
                    method,
                    sound(method),
                    Expect::Needs(VIEW_SEND, Some("crew")),
                ),
                row(
                    "crew.holdMember let go on",
                    method,
                    goes_on,
                    Expect::Needs(SEND_ANSWER_FULL, Some("crew")),
                ),
            ]
        }
        Method::ResumeCrew
        | Method::StartCrewGoal
        | Method::OpenCrewGoal
        | Method::SendCrewGoal
        | Method::UpdateCrewGoal
        | Method::LandCrewGoal
        | Method::SendCrewTask
        | Method::AnswerCrewTask
        | Method::MoveCrewTask
        | Method::MergeCrewTasks
        | Method::CloseCrewTask
        | Method::CreateCrewProject
        | Method::UpdateCrewProject
        | Method::DeleteCrewProject
        | Method::AddCrewMember
        | Method::UpdateCrewMember
        | Method::RemoveCrewMember
        | Method::MoveCrewMember
        | Method::SetCrewHandbook
        | Method::GiveCrewFolder
        | Method::EndCrewRest
        | Method::ApplyCrewLineup
        | Method::DismissCrewLineup => one(SEND_ANSWER_FULL, Some("crew")),
        Method::SetCrewMemberImage => one(SEND_ANSWER_FULL, Some("setMemberImage")),
        Method::BeginCrewImage => one(SEND_ANSWER_FULL, Some("beginCrewImage")),
        Method::FinishCrewImage => {
            let mut rows = one(SEND_ANSWER_FULL, Some("addCrewImage"));
            rows[0].setup = vec![
                (Method::BeginCrewImage, sound(Method::BeginCrewImage)),
                (Method::ImagePart, sound(Method::ImagePart)),
            ];
            rows
        }
        Method::GetList | Method::ListRows | Method::ListPath => one(&[View], Some("list")),
        Method::WatchList => one(&[View], Some("watchList")),
        Method::UnwatchList => one(&[], Some("unwatchList")),
        Method::RenameChat | Method::PinChat | Method::MoveProject | Method::ResetProjectOrder => {
            one(VIEW_SEND, Some("list"))
        }
        Method::DeleteChat => {
            let mut unconfirmed = sound(method);
            unconfirmed["confirm"] = json!(false);
            let mut stopping = sound(method);
            stopping["stop"] = json!(true);
            vec![
                row(
                    "list.delete",
                    method,
                    sound(method),
                    Expect::Needs(SEND_ANSWER_FULL, Some("list")),
                ),
                row(
                    "list.delete ending it in Linux",
                    method,
                    stopping,
                    Expect::Needs(SEND_ANSWER_FULL, Some("list")),
                ),
                row(
                    "list.delete unconfirmed",
                    method,
                    unconfirmed,
                    invalid("confirm"),
                ),
            ]
        }
        Method::StartInProject => start_here_rows(),
        Method::ToolDetail | Method::TaskOutput => {
            let reads = given(
                method.name(),
                method,
                sound(method),
                Expect::Needs(&[View], Some("chat")),
            );
            vec![not_given(&reads, "fullItems"), reads]
        }
        Method::ChatPanel
        | Method::RefreshPanel
        | Method::ListWorktrees
        | Method::WorktreeStatus => one(&[View], Some("chat")),
        Method::WatchPanel => one(&[View], Some("watchPanel")),
        Method::UnwatchPanel => one(&[], Some("unwatchPanel")),
        Method::StopChatTask | Method::ChatFiles | Method::EndChat => one(VIEW_SEND, Some("chat")),
        Method::CrewInbox
        | Method::CrewReviewComments
        | Method::CrewDigest
        | Method::CrewWatches
        | Method::CrewJobs
        | Method::CrewMachines
        | Method::CrewTaskDiff
        | Method::CrewWorktrees
        | Method::CrewAgents
        | Method::CrewOldWorktrees => one(&[View], Some("crew")),
        // Stopping a background job is as stopping a task.
        Method::StopCrewJob => one(VIEW_SEND, Some("crew")),
        Method::AnswerCrewAsk
        | Method::DismissCrewAsk
        | Method::SendBackCrewReview
        | Method::ForkCrewTask
        | Method::HandInCrewTask
        | Method::CancelCrewWatch
        | Method::OpenCrewGoalAnew
        | Method::ApproveCrewCommand
        | Method::RemoveCrewWorktree
        | Method::SetCrewAgentChoice
        | Method::CleanCrewOldWorktrees => one(SEND_ANSWER_FULL, Some("crew")),
        Method::CrewBatch => batch_rows(),
        Method::ChatSetting => setting_rows(),
        Method::BranchChat => branch_rows(),
        Method::CrewBoard | Method::CrewThread => crew4_rows(vec![given(
            method.name(),
            method,
            sound(method),
            Expect::Needs(&[View], Some("crew")),
        )]),
        // What the person says on the board reaches members as a message would.
        Method::PostCrewBoard | Method::SettleCrewThread | Method::WakeCrewThread => {
            crew4_rows(vec![given(
                method.name(),
                method,
                sound(method),
                Expect::Needs(SEND_ANSWER_FULL, Some("crew")),
            )])
        }
        Method::CrewHandover | Method::CrewFlow | Method::CrewDecisions => crew3_rows(vec![given(
            method.name(),
            method,
            sound(method),
            Expect::Needs(&[View], Some("crew")),
        )]),
        // Having the dashboard command run sooner is as reading the machines, which may run
        // their status command: it needs to send.
        Method::CrewDashboard => crew3_rows(vec![
            given(
                method.name(),
                method,
                sound(method),
                Expect::Needs(&[View], Some("crew")),
            ),
            given(
                "crew.dashboard refreshed",
                method,
                with(sound(method), json!({ "refresh": true })),
                Expect::Needs(VIEW_SEND, Some("crew")),
            ),
            given(
                "crew.dashboard of a path",
                method,
                json!({ "project": "../g1a2b3" }),
                invalid("project"),
            ),
        ]),
        Method::OpenChatTerminal
        | Method::CloseChatTerminal
        | Method::ResyncChatTerminal
        | Method::PressTerminalKeys
        | Method::SendToTerminal
        | Method::SizeChatTerminal
        | Method::ReleaseChatTerminal => terminal_rows(method),
        Method::RemoveWorktree => {
            let removes = Expect::Needs(SEND_ANSWER_FULL, Some("chat"));
            vec![
                row(method.name(), method, sound(method), removes.clone()),
                row(
                    "worktree.remove with what is nowhere else",
                    method,
                    with(sound(method), json!({ "unmerged": true })),
                    removes,
                ),
                row(
                    "worktree.remove unconfirmed",
                    method,
                    with(sound(method), json!({ "confirm": false })),
                    invalid("confirm"),
                ),
                row(
                    "worktree.remove by a path",
                    method,
                    with(sound(method), json!({ "worktree": "../w1" })),
                    invalid("worktree"),
                ),
            ]
        }
    }
}

/// Everything of a terminal needs every switch that acts and the terminal's own, and a session
/// given it; keys, a paste and a resync need the terminal open in the session as well.
fn terminal_rows(method: Method) -> Vec<Row> {
    let open = (Method::OpenChatTerminal, sound(Method::OpenChatTerminal));
    let with_open = |row: Row| Row {
        setup: vec![open.clone()],
        ..row
    };
    let reads = |name: &str, body: Value, expect: Expect| given(name, method, body, expect);
    let missing = Expect::Refused(ApiError::NotFound {
        what: cm_remote::api::Missing::Terminal,
    });
    let rows = match method {
        Method::OpenChatTerminal => vec![
            reads(
                "chatTerminal.open",
                sound(method),
                Expect::Needs(TERMINAL, Some("openTerminal")),
            ),
            reads(
                "chatTerminal.open naming a host",
                json!({ "chat": { "instance": INSTANCE, "session": api_support::SESSION, "host": "h1" } }),
                invalid("chat"),
            ),
            reads(
                "chatTerminal.open at the phone's size",
                with(sound(method), json!({ "size": { "cols": 46, "rows": 20 } })),
                Expect::Needs(TERMINAL, Some("openTerminal")),
            ),
            reads(
                "chatTerminal.open narrower than Claude Code reads",
                with(sound(method), json!({ "size": { "cols": 29, "rows": 20 } })),
                invalid("size"),
            ),
            reads(
                "chatTerminal.open taller than kept",
                with(
                    sound(method),
                    json!({ "size": { "cols": 46, "rows": 201 } }),
                ),
                invalid("size"),
            ),
        ],
        // Closing ends nothing but the phone's own following: it needs no switch. Once a switch
        // is off the terminal ended already (`a_terminal_ends_once_its_switch_goes_off`).
        Method::CloseChatTerminal => vec![
            reads(
                "chatTerminal.close of one not open",
                sound(method),
                Expect::Needs(&[], None),
            ),
            reads(
                "chatTerminal.close by a path",
                json!({ "terminal": "../t1" }),
                invalid("terminal"),
            ),
        ],
        Method::ResyncChatTerminal => vec![
            with_open(reads(
                "chatTerminal.resync",
                sound(method),
                Expect::Needs(TERMINAL, Some("resyncTerminal")),
            )),
            reads(
                "chatTerminal.resync of one not open",
                sound(method),
                missing.clone(),
            ),
        ],
        Method::PressTerminalKeys => vec![
            with_open(reads(
                "chatTerminal.keys",
                sound(method),
                Expect::Needs(TERMINAL, Some("keys")),
            )),
            with_open(reads(
                "chatTerminal.keys interrupt",
                with(sound(method), json!({ "keys": ["interrupt"] })),
                Expect::Needs(TERMINAL, Some("keys")),
            )),
            reads(
                "chatTerminal.keys of one not open",
                sound(method),
                missing.clone(),
            ),
            reads(
                "chatTerminal.keys none",
                with(sound(method), json!({ "keys": [] })),
                invalid("keys"),
            ),
            reads(
                "chatTerminal.keys too many",
                with(sound(method), json!({ "keys": vec!["up"; 17] })),
                Expect::Refused(ApiError::TooLarge {
                    field: "keys".to_owned(),
                    limit: 16,
                }),
            ),
            reads(
                "chatTerminal.keys a key no version has",
                with(sound(method), json!({ "keys": ["f1"] })),
                invalid("body"),
            ),
            reads(
                "chatTerminal.keys bytes",
                with(sound(method), json!({ "bytes": "G1tB" })),
                invalid("body"),
            ),
            reads(
                "chatTerminal.keys numbered 0",
                with(sound(method), json!({ "n": 0 })),
                invalid("n"),
            ),
            with_open(reads(
                "chatTerminal.keys of the wheel",
                with(sound(method), json!({ "keys": ["wheelUp", "wheelDown"] })),
                Expect::Needs(TERMINAL, Some("keys")),
            )),
        ],
        Method::SizeChatTerminal => vec![
            with_open(reads(
                "chatTerminal.size",
                sound(method),
                Expect::Needs(TERMINAL, Some("sizeTerminal")),
            )),
            reads(
                "chatTerminal.size of one not open",
                sound(method),
                missing.clone(),
            ),
            reads(
                "chatTerminal.size narrower than Claude Code reads",
                with(sound(method), json!({ "cols": 29 })),
                invalid("cols"),
            ),
            reads(
                "chatTerminal.size wider than kept",
                with(sound(method), json!({ "cols": 401 })),
                invalid("cols"),
            ),
            reads(
                "chatTerminal.size of a few rows",
                with(sound(method), json!({ "rows": 7 })),
                invalid("rows"),
            ),
        ],
        Method::ReleaseChatTerminal => vec![
            with_open(reads(
                "chatTerminal.release",
                sound(method),
                Expect::Needs(TERMINAL, Some("releaseTerminal")),
            )),
            reads(
                "chatTerminal.release of one not open",
                sound(method),
                Expect::Needs(TERMINAL, None),
            ),
            reads(
                "chatTerminal.release by a path",
                json!({ "terminal": "../t1" }),
                invalid("terminal"),
            ),
        ],
        Method::SendToTerminal => vec![
            with_open(reads(
                "chatTerminal.send",
                sound(method),
                Expect::Needs(TERMINAL, Some("paste")),
            )),
            with_open(reads(
                "chatTerminal.send a shell command",
                with(sound(method), json!({ "text": "!git status" })),
                Expect::Needs(TERMINAL, Some("paste")),
            )),
            with_open(reads(
                "chatTerminal.send pasted only",
                with(sound(method), json!({ "enter": false })),
                Expect::Needs(TERMINAL, Some("paste")),
            )),
            reads("chatTerminal.send to one not open", sound(method), missing),
            reads(
                "chatTerminal.send nothing",
                with(sound(method), json!({ "text": "" })),
                invalid("text"),
            ),
            reads(
                "chatTerminal.send without a key",
                with(sound(method), json!({ "key": "a key" })),
                invalid("key"),
            ),
        ],
        other => panic!("{other:?} is not a terminal's"),
    };
    let mut all: Vec<Row> = rows
        .iter()
        .filter(|row| matches!(row.expect, Expect::Needs(..)))
        .map(|row| Row {
            setup: Vec::new(),
            ..not_given(row, "chatTerminal")
        })
        .collect();
    all.extend(rows);
    all
}

/// `rows`, each also sent from a session not given `crew3`, refused for it.
fn crew3_rows(rows: Vec<Row>) -> Vec<Row> {
    let mut all: Vec<Row> = rows
        .iter()
        .filter(|row| matches!(row.expect, Expect::Needs(..)))
        .map(|row| not_given(row, "crew3"))
        .collect();
    all.extend(rows);
    all
}

/// `rows`, each also sent from a session not given `crew4`, refused for it.
fn crew4_rows(rows: Vec<Row>) -> Vec<Row> {
    let mut all: Vec<Row> = rows
        .iter()
        .filter(|row| matches!(row.expect, Expect::Needs(..)))
        .map(|row| not_given(row, "crew4"))
        .collect();
    all.extend(rows);
    all
}

/// What `crew3` added to requests older than it: approving for good needs what approving does,
/// the settings of the goals leads open what the project's others do.
fn crew3_field_rows() -> Vec<Row> {
    let full = Expect::Needs(SEND_ANSWER_FULL, Some("crew"));
    crew3_rows(vec![
        given(
            "crew.approve for good",
            Method::ApproveCrewCommand,
            json!({ "task": "t4k2az", "question": "q_1", "approve": true, "always": true }),
            full.clone(),
        ),
        given(
            "crew.approve refusing for good",
            Method::ApproveCrewCommand,
            json!({ "task": "t4k2az", "question": "q_1", "approve": false, "always": true }),
            invalid("always"),
        ),
        given(
            "crew.updateProject goals leads open",
            Method::UpdateCrewProject,
            json!({ "project": "g1a2b3", "leadsOpenGoals": true, "maxOpenGoals": 100 }),
            full,
        ),
        given(
            "crew.tasks of a result",
            Method::CrewTasks,
            json!({ "project": "g1a2b3", "result": "landed" }),
            Expect::Needs(&[View], Some("crew")),
        ),
    ])
}

/// What names Codex needs what the same request needs of Claude, from a session given `codex`.
fn codex_rows() -> Vec<Row> {
    let codex = json!({ "provider": "codex" });
    let worker = json!({ "codex": INSTANCE });
    let member = |method: Method| {
        let mut body = sound(method);
        body["member"]["worker"] = worker.clone();
        body
    };
    let full = Expect::Needs(SEND_ANSWER_FULL, Some("crew"));
    let rows = [
        (
            Method::AccountOptions,
            with(sound(Method::AccountOptions), codex.clone()),
            Expect::Needs(VIEW_SEND, Some("accountOptions")),
        ),
        (
            Method::StartChat,
            with(sound(Method::StartChat), codex.clone()),
            Expect::Needs(VIEW_SEND, Some("start")),
        ),
        (
            Method::StartInProject,
            with(sound(Method::StartInProject), codex),
            Expect::Needs(VIEW_SEND, Some("list")),
        ),
        (
            Method::ChatSetting,
            json!({ "chat": chat_json(), "key": "k-set", "action": { "kind": "tier", "tier": "fast" } }),
            Expect::Needs(SEND_ANSWER_FULL, Some("chat")),
        ),
        (
            Method::CrewChoices,
            json!({ "worker": worker }),
            Expect::Needs(VIEW_SEND, Some("crew")),
        ),
        (
            Method::EndCrewRest,
            json!({ "worker": worker }),
            full.clone(),
        ),
        (
            Method::AddCrewMember,
            member(Method::AddCrewMember),
            full.clone(),
        ),
        (
            Method::UpdateCrewMember,
            member(Method::UpdateCrewMember),
            full,
        ),
    ];
    rows.into_iter()
        .map(|(method, body, expect)| {
            given(format!("{} of codex", method.name()), method, body, expect)
        })
        .flat_map(|row| [not_given(&row, "codex"), row])
        .collect()
}

/// A batch that holds tasks back needs what stopping one needs; any other makes 協作 move.
fn batch_rows() -> Vec<Row> {
    let batch = |name: &str, extra: Value, expect: Expect| {
        let body = with(
            json!({ "key": "k-batch", "tasks": ["t4k2az", "ta7k2"] }),
            extra,
        );
        row(
            format!("crew.batch {name}"),
            Method::CrewBatch,
            body,
            expect,
        )
    };
    let moves = Expect::Needs(SEND_ANSWER_FULL, Some("crew"));
    vec![
        batch(
            "stop",
            json!({ "action": "stop" }),
            Expect::Needs(VIEW_SEND, Some("crew")),
        ),
        batch(
            "send",
            json!({ "action": "send", "text": "先跑測試" }),
            moves.clone(),
        ),
        batch(
            "close",
            json!({ "action": "close", "how": "kept" }),
            moves.clone(),
        ),
        batch(
            "move",
            json!({ "action": "move", "member": "m1a2b3" }),
            moves.clone(),
        ),
        batch("first", json!({ "action": "first" }), moves.clone()),
        batch("continue", json!({ "action": "continue" }), moves),
        batch(
            "an action no version has",
            json!({ "action": "archive" }),
            invalid("body"),
        ),
    ]
}

/// Every setting beside the model changes the conversation: all four switches.
fn setting_rows() -> Vec<Row> {
    let changes = Expect::Needs(SEND_ANSWER_FULL, Some("chat"));
    let setting = |name: &str, action: Value, expect: Expect| {
        let body = json!({ "chat": chat_json(), "key": "k-set", "action": action });
        row(
            format!("chat.setting {name}"),
            Method::ChatSetting,
            body,
            expect,
        )
    };
    vec![
        setting(
            "fast",
            json!({ "kind": "fast", "isOn": true }),
            changes.clone(),
        ),
        setting(
            "outputStyle",
            json!({ "kind": "outputStyle", "name": "Explanatory" }),
            changes.clone(),
        ),
        setting(
            "ultracode",
            json!({ "kind": "ultracode", "isOn": false }),
            changes.clone(),
        ),
        setting(
            "engine",
            json!({ "kind": "engine", "engine": "desktop" }),
            changes.clone(),
        ),
        setting(
            "engine of the account",
            json!({ "kind": "engine" }),
            changes.clone(),
        ),
        setting(
            "reconnectMcp",
            json!({ "kind": "reconnectMcp", "server": "all" }),
            changes,
        ),
        setting(
            "an engine no version has",
            json!({ "kind": "engine", "engine": "api" }),
            invalid("body"),
        ),
        setting(
            "a style with a line break",
            json!({ "kind": "outputStyle", "name": "a\nb" }),
            invalid("name"),
        ),
        setting(
            "a setting no version has",
            json!({ "kind": "theme", "name": "dark" }),
            invalid("body"),
        ),
    ]
}

/// A copy of a conversation goes on as a new one: all four switches, whichever kind.
fn branch_rows() -> Vec<Row> {
    let copies = Expect::Needs(SEND_ANSWER_FULL, Some("chat"));
    let branch = |name: &str, extra: Value, expect: Expect| {
        let body = with(json!({ "chat": chat_json(), "key": "k-branch" }), extra);
        row(
            format!("chat.branch {name}"),
            Method::BranchChat,
            body,
            expect,
        )
    };
    vec![
        branch(
            "rewind",
            json!({ "kind": "rewind", "from": "i-user" }),
            copies.clone(),
        ),
        branch(
            "fork",
            json!({ "kind": "fork", "from": "i-reply" }),
            copies.clone(),
        ),
        branch("duplicate", json!({ "kind": "duplicate" }), copies.clone()),
        branch(
            "fork confirmed",
            json!({ "kind": "fork", "from": "i-reply", "confirmDangerous": true }),
            copies,
        ),
        branch(
            "rewind from nowhere",
            json!({ "kind": "rewind" }),
            invalid("from"),
        ),
        branch(
            "duplicate from an item",
            json!({ "kind": "duplicate", "from": "i-user" }),
            invalid("from"),
        ),
        branch(
            "a kind no version has",
            json!({ "kind": "merge", "from": "i-user" }),
            invalid("body"),
        ),
        branch(
            "naming a file",
            json!({ "kind": "rewind", "from": "i-user", "files": true }),
            invalid("body"),
        ),
    ]
}

/// `list.start` needs what `chat.start` needs, mode by mode.
fn start_here_rows() -> Vec<Row> {
    let start = |extra: Value| {
        let mut body = sound(Method::StartInProject);
        if let (Some(body), Some(extra)) = (body.as_object_mut(), extra.as_object()) {
            body.extend(extra.clone());
        }
        body
    };
    let mut rows = vec![
        row(
            "list.start",
            Method::StartInProject,
            start(json!({})),
            Expect::Needs(VIEW_SEND, Some("list")),
        ),
        row(
            "list.start with a slash command",
            Method::StartInProject,
            start(json!({ "text": "/init" })),
            refused_because("slashCommand"),
        ),
        row(
            "list.start naming a folder",
            Method::StartInProject,
            start(json!({ "folder": "f1" })),
            invalid("body"),
        ),
        given(
            "list.start with a slash command given",
            Method::StartInProject,
            start(json!({ "text": "/init" })),
            Expect::Needs(SEND_ANSWER_FULL, Some("list")),
        ),
    ];
    let in_worktree = given(
        "list.start in a worktree",
        Method::StartInProject,
        start(json!({ "worktree": { "name": "login-errors", "base": "head" } })),
        Expect::Needs(SEND_ANSWER_FULL, Some("list")),
    );
    rows.push(not_given(&in_worktree, "worktreeStart"));
    rows.push(in_worktree);
    for mode in MODES {
        let name = mode_json(mode);
        let [_, _, _, plain, confirmed] = mode_row(mode);
        let as_list = |expect: Expect| match expect {
            Expect::Needs(needs, Some("start")) => Expect::Needs(needs, Some("list")),
            other => other,
        };
        rows.push(row(
            format!("list.start in {name}"),
            Method::StartInProject,
            start(json!({ "mode": name })),
            as_list(plain),
        ));
        rows.push(row(
            format!("list.start in {name} confirmed"),
            Method::StartInProject,
            start(json!({ "mode": name, "confirmDangerous": true })),
            as_list(confirmed),
        ));
    }
    rows
}

fn command(name: impl Into<String>, action: Value, expect: Expect) -> Row {
    let body = json!({ "chat": chat_json(), "key": "k-1", "action": action });
    row(name, Method::Command, body, expect)
}

fn answer(name: impl Into<String>, answer: Value, expect: Expect) -> Row {
    command(
        name,
        json!({ "kind": "answer", "card": "request-7", "answer": answer }),
        expect,
    )
}

fn command_rows() -> Vec<Row> {
    let sends = Expect::Needs(VIEW_SEND, Some("command"));
    let answers = Expect::Needs(VIEW_ANSWER, Some("command"));
    let mut rows = vec![
        command(
            "send",
            json!({ "kind": "send", "text": "run the tests" }),
            sends.clone(),
        ),
        command(
            "send now",
            json!({ "kind": "send", "text": "now", "when": "now" }),
            sends.clone(),
        ),
        command(
            "send images",
            json!({ "kind": "send", "text": "看圖", "images": ["img-1"] }),
            sends.clone(),
        ),
        command(
            "send a slash command",
            json!({ "kind": "send", "text": " /compact" }),
            refused_because("slashCommand"),
        ),
        command("stop", json!({ "kind": "stop" }), sends.clone()),
        command(
            "setModel",
            json!({ "kind": "setModel", "model": "opus" }),
            sends.clone(),
        ),
        command(
            "setEffort",
            json!({ "kind": "setEffort", "level": "max" }),
            refused_because("setEffort"),
        ),
        command(
            "unqueue back to the box",
            json!({ "kind": "unqueue", "entry": "q1", "isBackToBox": true }),
            sends.clone(),
        ),
        command(
            "unqueue away",
            json!({ "kind": "unqueue", "entry": "q1" }),
            sends.clone(),
        ),
        command(
            "retry",
            json!({ "kind": "retry" }),
            refused_because("retry"),
        ),
        command(
            "an action no version has",
            json!({ "kind": "rewind", "to": "i-1" }),
            invalid("body"),
        ),
        answer(
            "allow",
            json!({ "kind": "permission", "decision": "allow" }),
            answers.clone(),
        ),
        // Both keep applying: an option may be a rule kept in the settings, a directory or a
        // mode, and allowing for the session adds every option the card has. The answer names
        // an option by its index alone, so one that only switches to acceptEdits looks the same.
        answer(
            "allow with an option",
            json!({ "kind": "permission", "decision": "allow", "option": 0 }),
            Expect::Needs(ANSWER_FULL, Some("command")),
        ),
        answer(
            "allow for the session",
            json!({ "kind": "permission", "decision": "allowSession" }),
            Expect::Needs(ANSWER_FULL, Some("command")),
        ),
        answer(
            "deny",
            json!({ "kind": "permission", "decision": "deny", "note": "not now" }),
            answers.clone(),
        ),
        answer(
            "deny with an option",
            json!({ "kind": "permission", "decision": "deny", "option": 0 }),
            invalid("answer.option"),
        ),
        answer(
            "an unknown decision",
            json!({ "kind": "permission", "decision": "maybe" }),
            refused_because("answer.decision"),
        ),
        answer(
            "question",
            json!({ "kind": "question", "answers": [{ "labels": ["A"] }] }),
            answers.clone(),
        ),
        answer(
            "keep planning",
            json!({ "kind": "plan", "decision": { "kind": "keepPlanning", "note": "smaller" } }),
            answers.clone(),
        ),
        answer(
            "an unknown plan decision",
            json!({ "kind": "plan", "decision": { "kind": "shelve" } }),
            invalid("body"),
        ),
        answer(
            "subSession",
            json!({ "kind": "subSession", "isStarted": true }),
            refused_because("subSession"),
        ),
        answer(
            "terminal",
            json!({ "kind": "terminal" }),
            refused_because("terminal"),
        ),
        answer(
            "an unknown answer",
            json!({ "kind": "vote" }),
            invalid("body"),
        ),
    ];
    // An answer given on a notification says what that notification showed.
    let named = |name: &str| rows.iter().find(|row| row.name == name).cloned().unwrap();
    let (allow, plain_send) = (named("allow"), named("send"));
    let mut seen = allow.clone();
    seen.name = "allow from a notification".to_owned();
    seen.body["seen"] = json!("0123456789abcdef0123456789abcdef");
    rows.push(seen);
    let mut seen_send = plain_send;
    seen_send.name = "a send that says what a notification showed".to_owned();
    seen_send.body["seen"] = json!("0123456789abcdef0123456789abcdef");
    seen_send.expect = invalid("seen");
    rows.push(seen_send);
    for (name, value) in [
        ("a seen that is no digest", json!("0123")),
        (
            "a seen in capitals",
            json!("0123456789ABCDEF0123456789ABCDEF"),
        ),
        ("a seen that is no text", json!(7)),
    ] {
        let mut wrong = allow.clone();
        wrong.name = name.to_owned();
        wrong.body["seen"] = value;
        wrong.expect = invalid("seen");
        rows.push(wrong);
    }
    rows.extend(given_command_rows());
    let mut desktop = rows[0].clone();
    desktop.name = "a desktop window's viewer".to_owned();
    desktop.body["viewer"] = json!("window-1");
    desktop.expect = refused_because("viewer");
    rows.push(desktop);
    for mode in MODES {
        let name = mode_json(mode);
        let [switch, confirmed, approve, _, _] = mode_row(mode);
        rows.push(command(
            format!("setMode {name}"),
            json!({ "kind": "setMode", "mode": name }),
            switch,
        ));
        rows.push(command(
            format!("setMode {name} confirmed"),
            json!({ "kind": "setMode", "mode": name, "confirmDangerous": true }),
            confirmed,
        ));
        rows.push(answer(
            format!("approve the plan, then {name}"),
            json!({ "kind": "plan", "decision": { "kind": "approve", "then": name } }),
            approve,
        ));
    }
    rows
}

/// What a session given all it asked for may send, and what each needs.
fn given_command_rows() -> Vec<Row> {
    let full = Expect::Needs(SEND_ANSWER_FULL, Some("command"));
    let given_command = |name: &str, action: Value, expect: Expect| {
        let body = json!({ "chat": chat_json(), "key": "k-1", "action": action });
        given(format!("{name} given"), Method::Command, body, expect)
    };
    let given_answer = |name: &str, answer: Value, expect: Expect| {
        given_command(
            name,
            json!({ "kind": "answer", "card": "request-7", "answer": answer }),
            expect,
        )
    };
    vec![
        given_command(
            "send a slash command",
            json!({ "kind": "send", "text": " /compact" }),
            full.clone(),
        ),
        given_command(
            "setEffort",
            json!({ "kind": "setEffort", "level": "max" }),
            full.clone(),
        ),
        given_command(
            "retry",
            json!({ "kind": "retry" }),
            Expect::Needs(VIEW_SEND, Some("command")),
        ),
        given_command(
            "send",
            json!({ "kind": "send", "text": "run the tests" }),
            Expect::Needs(VIEW_SEND, Some("command")),
        ),
        given_answer(
            "start the sub-session",
            json!({ "kind": "subSession", "isStarted": true }),
            full,
        ),
        given_answer(
            "skip the sub-session",
            json!({ "kind": "subSession", "isStarted": false }),
            Expect::Needs(VIEW_ANSWER, Some("command")),
        ),
        given_answer(
            "skip the questions",
            json!({ "kind": "question", "answers": [], "isSkipped": true }),
            Expect::Needs(VIEW_ANSWER, Some("command")),
        ),
        // A phone given the terminal may move a card to it, where it is answered with keys.
        given_answer(
            "terminal",
            json!({ "kind": "terminal" }),
            Expect::Needs(TERMINAL, Some("command")),
        ),
        // Skipping a card whole is not for an older phone.
        answer(
            "skip the questions",
            json!({ "kind": "question", "answers": [], "isSkipped": true }),
            refused_because("skipQuestions"),
        ),
    ]
}

fn start(extra: Value) -> Value {
    let mut body = sound(Method::StartChat);
    for (key, value) in extra.as_object().unwrap() {
        body[key] = value.clone();
    }
    body
}

fn start_rows() -> Vec<Row> {
    let starts = Expect::Needs(VIEW_SEND, Some("start"));
    let mut rows = vec![
        row(
            "chat.start",
            Method::StartChat,
            start(json!({})),
            starts.clone(),
        ),
        row(
            "chat.start with images",
            Method::StartChat,
            start(json!({ "images": ["img-1"] })),
            starts.clone(),
        ),
        row(
            "chat.start with a slash command",
            Method::StartChat,
            start(json!({ "text": "/init" })),
            refused_because("slashCommand"),
        ),
        row(
            "chat.start in a worktree",
            Method::StartChat,
            start(json!({ "worktree": "feature" })),
            invalid("body"),
        ),
        given(
            "chat.start with a slash command given",
            Method::StartChat,
            start(json!({ "text": "/init" })),
            Expect::Needs(SEND_ANSWER_FULL, Some("start")),
        ),
        given(
            "chat.start in a worktree Claude Code names",
            Method::StartChat,
            start(json!({ "worktree": {} })),
            Expect::Needs(SEND_ANSWER_FULL, Some("start")),
        ),
        given(
            "chat.start in a worktree of a name no worktree takes",
            Method::StartChat,
            start(json!({ "worktree": { "name": "../up" } })),
            invalid("worktree.name"),
        ),
        given(
            "chat.start in a worktree from a base no version has",
            Method::StartChat,
            start(json!({ "worktree": { "base": "tag" } })),
            refused_because("worktree.base"),
        ),
        given(
            "chat.start in a worktree with a path",
            Method::StartChat,
            start(json!({ "worktree": { "name": "w", "path": "/tmp" } })),
            invalid("body"),
        ),
    ];
    let in_worktree = given(
        "chat.start in a worktree of a name",
        Method::StartChat,
        start(json!({ "worktree": { "name": "login-errors", "base": "fresh" } })),
        Expect::Needs(SEND_ANSWER_FULL, Some("start")),
    );
    rows.push(not_given(&in_worktree, "worktreeStart"));
    rows.push(in_worktree);
    for mode in MODES {
        let name = mode_json(mode);
        let [_, _, _, plain, confirmed] = mode_row(mode);
        rows.push(row(
            format!("chat.start in {name}"),
            Method::StartChat,
            start(json!({ "mode": name })),
            plain,
        ));
        rows.push(row(
            format!("chat.start in {name} confirmed"),
            Method::StartChat,
            start(json!({ "mode": name, "confirmDangerous": true })),
            confirmed,
        ));
    }
    rows
}

fn every_row() -> Vec<Row> {
    Method::ALL
        .iter()
        .flat_map(|method| rows(*method))
        .chain(crew3_field_rows())
        .chain(codex_rows())
        .collect()
}

// --- running a row ---------------------------------------------------------------------------

fn wire(method: Method, body: &Value) -> Request {
    Request {
        id: RequestId(1),
        method: method.name().to_owned(),
        body: Zeroizing::new(body.to_string().into_bytes()),
    }
}

fn send_to(
    dispatcher: &mut Dispatcher,
    computer: &mut FakeComputer,
    limits: &mut RateLimits,
    method: Method,
    body: &Value,
) -> Result<ApiResponse, ApiError> {
    match dispatcher.handle(computer, limits, &wire(method, body), Instant::now()) {
        Ok(answer) => Ok(ApiResponse::decode(method, &answer).unwrap()),
        Err(error) => Err(ApiError::from_remote(&error)),
    }
}

/// The row's answer under `granted`, and the computer as the request left it.
fn run(row: &Row, granted: &PhoneCapabilities) -> (Result<ApiResponse, ApiError>, FakeComputer) {
    let mut dispatcher = Dispatcher::new(PhoneCapabilities::all());
    let mut limits = RateLimits::new();
    let mut computer = FakeComputer::default();
    if row.is_given {
        let result = send_to(
            &mut dispatcher,
            &mut computer,
            &mut limits,
            Method::GetComputer,
            &chat::hello(),
        );
        assert!(result.is_ok(), "{}: computer.get: {result:?}", row.name);
    }
    for (method, body) in &row.setup {
        let result = send_to(&mut dispatcher, &mut computer, &mut limits, *method, body);
        assert!(result.is_ok(), "{}: setup {method:?}: {result:?}", row.name);
    }
    dispatcher.set_capabilities(granted.clone()).unwrap();
    let mut computer = FakeComputer::default();
    let result = send_to(
        &mut dispatcher,
        &mut computer,
        &mut limits,
        row.method,
        &row.body,
    );
    (result, computer)
}

fn sorted(capabilities: &[PhoneCapability]) -> BTreeSet<PhoneCapability> {
    capabilities.iter().copied().collect()
}

fn check(row: &Row) {
    let name = &row.name;
    match &row.expect {
        Expect::Needs(needs, call) => {
            let granted = if row.is_given {
                chat::granted()
            } else {
                cm_remote::api::Granted::none()
            };
            let decoded =
                ApiRequest::decode_granted(row.method, row.body.to_string().as_bytes(), &granted)
                    .unwrap();
            assert_eq!(
                sorted(&decoded.capabilities()),
                sorted(needs),
                "{name}: the phone's reading"
            );
            let called: Vec<&str> = call.iter().copied().collect();
            for granted in [PhoneCapabilities::all(), PhoneCapabilities::of(needs)] {
                let (result, computer) = run(row, &granted);
                assert!(result.is_ok(), "{name} with {granted:?}: {result:?}");
                assert_eq!(computer.calls, called, "{name} with {granted:?}");
            }
            for missing in needs.iter() {
                let lacking = PhoneCapabilities::all().without(*missing);
                let (result, computer) = run(row, &lacking);
                assert_eq!(
                    result,
                    Err(ApiError::NotAllowed {
                        capability: *missing
                    }),
                    "{name} without {missing:?}"
                );
                assert!(
                    computer.calls.is_empty(),
                    "{name} without {missing:?}: the computer was asked"
                );
            }
            if let Some(first) = needs.first() {
                let (result, computer) = run(row, &PhoneCapabilities::none());
                assert!(
                    matches!(result, Err(ApiError::NotAllowed { capability }) if needs.contains(&capability)),
                    "{name} with nothing: {result:?}, needs {first:?} first"
                );
                assert!(computer.calls.is_empty());
            }
        }
        Expect::Refused(error) => {
            for granted in [
                PhoneCapabilities::all(),
                PhoneCapabilities::default(),
                PhoneCapabilities::none(),
            ] {
                let (result, computer) = run(row, &granted);
                let is_expected = result.as_ref() == Err(error)
                    || (granted != PhoneCapabilities::all()
                        && matches!(result, Err(ApiError::NotAllowed { .. })));
                assert!(
                    is_expected,
                    "{name} with {granted:?}: {result:?}, expected {error:?}"
                );
                assert!(
                    computer.calls.is_empty(),
                    "{name} with {granted:?}: the computer was asked"
                );
            }
        }
    }
}

#[test]
fn every_row_of_the_table_holds() {
    let rows = every_row();
    for row in &rows {
        check(row);
    }
    // Every method has a row and is the one its rows send.
    for method in Method::ALL {
        let mine: Vec<&Row> = rows.iter().filter(|row| row.method == *method).collect();
        assert!(!mine.is_empty(), "{method:?} has no row");
    }
}

#[test]
fn the_table_has_a_row_for_every_kind_of_action_answer_and_mode() {
    let rows = every_row();
    let commands: Vec<ChatCommand> = rows
        .iter()
        .filter(|row| row.method == Method::Command)
        .filter_map(|row| serde_json::from_value(row.body.clone()).ok())
        .collect();
    let actions: BTreeSet<&str> = commands
        .iter()
        .map(|command| action_name(&command.action))
        .collect();
    assert_eq!(actions, ACTIONS.into_iter().collect());
    let answers: BTreeSet<&str> = rows
        .iter()
        .filter_map(|row| row.body.pointer("/action/answer").cloned())
        .map(|answer| serde_json::from_value::<CardAnswer>(answer).unwrap_or(CardAnswer::Unknown))
        .map(|answer| answer_name(&answer))
        .collect();
    assert_eq!(answers, ANSWERS.into_iter().collect());
    for mode in MODES {
        let name = mode_json(mode);
        for place in ["/action/mode", "/action/answer/decision/then", "/mode"] {
            assert!(
                rows.iter()
                    .any(|row| row.body.pointer(place) == Some(&json!(name))),
                "no row puts {name} in {place}"
            );
        }
    }
}

/// Full access is needed exactly where a mode or an answer lets Claude run commands without
/// asking: the rows and the shared rule agree. 駕駛員 always may, so what makes 協作 move needs it
/// too, with the switches to send and to answer; and deleting a conversation, which cannot be
/// undone, needs all four.
#[test]
fn full_access_is_needed_exactly_where_claude_would_run_commands_without_asking() {
    for row in every_row() {
        let Expect::Needs(needs, _) = row.expect else {
            continue;
        };
        // What one can do in a terminal is no less than what full access allows.
        let is_terminal = row.method.name().starts_with("chatTerminal.")
            || row.body.pointer("/action/answer/kind") == Some(&json!("terminal"));
        if is_terminal && !needs.is_empty() {
            assert_eq!(needs, TERMINAL, "{}", row.name);
            continue;
        }
        if row.method.name().starts_with("crew.") && needs.contains(&FullAccess) {
            assert_eq!(needs, SEND_ANSWER_FULL, "{}", row.name);
            continue;
        }
        if row.method == Method::DeleteChat || changes_beyond_a_message(&row) {
            assert_eq!(needs, SEND_ANSWER_FULL, "{}", row.name);
            continue;
        }
        let mode = ["/action/mode", "/action/answer/decision/then", "/mode"]
            .iter()
            .find_map(|place| row.body.pointer(place))
            .map(|mode| serde_json::from_value::<PermissionModeId>(mode.clone()).unwrap());
        let keeps_applying = row.body.pointer("/action/answer/option").is_some()
            || row.body.pointer("/action/answer/decision") == Some(&json!("allowSession"));
        let is_dangerous = mode.is_some_and(mode_needs_full_access) || keeps_applying;
        assert_eq!(needs.contains(&FullAccess), is_dangerous, "{}", row.name);
    }
}

/// Whether a row changes the conversation beyond a message, which needs all four switches
/// wherever it stands: a setting, a copy, a worktree, a slash command, the effort, a sub-session
/// started.
fn changes_beyond_a_message(row: &Row) -> bool {
    let is_slash = |place: &str| {
        row.body
            .pointer(place)
            .and_then(Value::as_str)
            .is_some_and(|text| text.trim_start().starts_with('/'))
    };
    matches!(
        row.method,
        Method::ChatSetting | Method::BranchChat | Method::RemoveWorktree
    ) || row.body.pointer("/worktree").is_some_and(Value::is_object)
        || is_slash("/action/text")
        || is_slash("/text")
        || row.body.pointer("/action/kind") == Some(&json!("setEffort"))
        || row.body.pointer("/action/answer/isStarted") == Some(&json!(true))
}

/// A phone acts only on what it may see: every row that needs the switch to send or to answer
/// needs view as well.
#[test]
fn sending_and_answering_need_view_in_every_row() {
    for row in every_row() {
        let Expect::Needs(needs, _) = row.expect else {
            continue;
        };
        if needs.contains(&Send) || needs.contains(&Answer) {
            assert!(needs.contains(&View), "{}", row.name);
        }
    }
}

/// Pinned by name rather than through the shared rule: `acceptEdits` needs no full access in any
/// place a mode goes, and `auto`, `bypass` and a mode this version does not know still do.
#[test]
fn accept_edits_needs_no_full_access_and_auto_bypass_and_unknown_modes_still_do() {
    use PermissionModeId::{AcceptEdits, Auto, Bypass, Unknown};
    assert!(!mode_needs_full_access(AcceptEdits));
    for mode in [Auto, Bypass, Unknown] {
        assert!(mode_needs_full_access(mode), "{mode:?}");
    }
    let ordinary = PhoneCapabilities::default();
    for name in [
        "setMode acceptEdits",
        "setMode acceptEdits confirmed",
        "approve the plan, then acceptEdits",
        "chat.start in acceptEdits",
        "chat.start in acceptEdits confirmed",
    ] {
        let (result, computer) = run(&find(name), &ordinary);
        assert!(result.is_ok(), "{name}: {result:?}");
        assert_eq!(computer.calls.len(), 1, "{name}");
    }
    let not_allowed = ApiError::NotAllowed {
        capability: FullAccess,
    };
    for name in [
        "setMode auto",
        "setMode auto confirmed",
        "approve the plan, then auto",
        "chat.start in auto",
        "chat.start in auto confirmed",
        "setMode bypass confirmed",
        "chat.start in bypass confirmed",
    ] {
        let row = find(name);
        let (result, computer) = run(&row, &ordinary);
        assert_eq!(result, Err(not_allowed.clone()), "{name}");
        assert!(computer.calls.is_empty(), "{name}");
        assert!(run(&row, &PhoneCapabilities::all()).0.is_ok(), "{name}");
    }

    // Where the conversation already is, which only the computer knows.
    let refused = Err(not_allowed);
    let action = |name: &str| {
        serde_json::from_value::<ChatCommand>(find(name).body)
            .unwrap()
            .action
    };
    for carries_on in [action("send"), action("allow"), action("question")] {
        assert_eq!(check_in_mode(&carries_on, AcceptEdits, &ordinary), Ok(()));
        for mode in [Auto, Bypass, Unknown] {
            assert_eq!(
                check_in_mode(&carries_on, mode, &ordinary),
                refused,
                "{mode:?}"
            );
        }
    }
    assert_eq!(check_start_mode(AcceptEdits, &ordinary), Ok(()));
    for mode in [Auto, Bypass, Unknown] {
        assert_eq!(check_start_mode(mode, &ordinary), refused, "{mode:?}");
    }
}

/// Where Claude runs commands without asking (`auto`, `bypass`), no permission request is left to
/// answer: a phone with full access but not the switch to answer may not choose such a mode, start
/// in it or keep it going, in any place a mode goes, and may still stop it or take it back to a
/// mode that asks.
#[test]
fn auto_and_bypass_need_the_switch_to_answer_as_well_in_every_place_a_mode_goes() {
    use PermissionModeId::{Auto, Bypass, Default, Unknown};
    let full_only = PhoneCapabilities::all().without(Answer);
    let not_allowed = ApiError::NotAllowed { capability: Answer };
    for name in [
        "setMode auto",
        "setMode auto confirmed",
        "approve the plan, then auto",
        "chat.start in auto",
        "chat.start in auto confirmed",
        "setMode bypass confirmed",
        "chat.start in bypass confirmed",
    ] {
        let row = find(name);
        let (result, computer) = run(&row, &full_only);
        assert_eq!(result, Err(not_allowed.clone()), "{name}");
        assert!(computer.calls.is_empty(), "{name}");
        assert!(run(&row, &PhoneCapabilities::all()).0.is_ok(), "{name}");
    }
    let action = |name: &str| {
        serde_json::from_value::<ChatCommand>(find(name).body)
            .unwrap()
            .action
    };
    for mode in [Auto, Bypass, Unknown] {
        assert_eq!(
            check_in_mode(&action("send"), mode, &full_only),
            Err(not_allowed.clone()),
            "{mode:?}"
        );
        assert_eq!(
            check_start_mode(mode, &full_only),
            Err(not_allowed.clone()),
            "{mode:?}"
        );
        for settles in [action("stop"), action("setMode default")] {
            assert_eq!(
                check_in_mode(&settles, mode, &full_only),
                Ok(()),
                "{mode:?}"
            );
        }
        assert_eq!(
            check_in_mode(&action("send"), mode, &PhoneCapabilities::all()),
            Ok(())
        );
    }
    assert_eq!(check_in_mode(&action("send"), Default, &full_only), Ok(()));
}

/// In `acceptEdits` Claude changes files without asking, the project's settings and hooks among
/// them: a phone that may send but not answer may not choose it, start in it or keep it going,
/// and may still stop it or take it back to a mode that asks.
#[test]
fn accept_edits_needs_the_switch_to_answer_in_every_place_a_mode_goes() {
    use PermissionModeId::{AcceptEdits, Default};
    let cannot_answer = PhoneCapabilities::default().without(Answer);
    let not_allowed = ApiError::NotAllowed { capability: Answer };
    for name in [
        "setMode acceptEdits",
        "setMode acceptEdits confirmed",
        "chat.start in acceptEdits",
        "chat.start in acceptEdits confirmed",
    ] {
        let row = find(name);
        let (result, computer) = run(&row, &cannot_answer);
        assert_eq!(result, Err(not_allowed.clone()), "{name}");
        assert!(computer.calls.is_empty(), "{name}");
        assert!(run(&row, &PhoneCapabilities::default()).0.is_ok(), "{name}");
    }
    for name in ["setMode default", "setMode plan", "stop", "send"] {
        let (result, _) = run(&find(name), &cannot_answer);
        assert!(result.is_ok(), "{name}: {result:?}");
    }
    let action = |name: &str| {
        serde_json::from_value::<ChatCommand>(find(name).body)
            .unwrap()
            .action
    };
    assert_eq!(
        check_in_mode(&action("send"), AcceptEdits, &cannot_answer),
        Err(not_allowed.clone())
    );
    assert_eq!(
        check_in_mode(&action("send"), Default, &cannot_answer),
        Ok(())
    );
    for settles in [action("stop"), action("setMode default")] {
        assert_eq!(check_in_mode(&settles, AcceptEdits, &cannot_answer), Ok(()));
    }
    assert_eq!(
        check_start_mode(AcceptEdits, &cannot_answer),
        Err(not_allowed)
    );
}

/// An answer given on a notification reaches the computer with what that notification showed;
/// any other command says nothing of it.
#[test]
fn what_a_notification_showed_reaches_the_computer_with_the_answer() {
    let (result, computer) = run(
        &find("allow from a notification"),
        &PhoneCapabilities::default(),
    );
    assert!(result.is_ok(), "{result:?}");
    assert_eq!(
        computer
            .seen
            .first()
            .copied()
            .flatten()
            .map(|seen| seen.to_hex()),
        Some("0123456789abcdef0123456789abcdef".to_owned())
    );
    let (_, computer) = run(&find("allow"), &PhoneCapabilities::default());
    assert_eq!(computer.seen, [None]);
}

// --- switches changed in the middle of a session ---------------------------------------------

struct Session {
    dispatcher: Dispatcher,
    computer: FakeComputer,
    limits: RateLimits,
}

impl Session {
    fn new(granted: PhoneCapabilities) -> Self {
        Self {
            dispatcher: Dispatcher::new(granted),
            computer: FakeComputer::default(),
            limits: RateLimits::new(),
        }
    }

    fn ask(&mut self, method: Method, body: &Value) -> Result<ApiResponse, ApiError> {
        self.computer.calls.clear();
        send_to(
            &mut self.dispatcher,
            &mut self.computer,
            &mut self.limits,
            method,
            body,
        )
    }

    fn set(&mut self, granted: PhoneCapabilities) {
        self.dispatcher.set_capabilities(granted).unwrap();
    }
}

fn find(name: &str) -> Row {
    every_row()
        .into_iter()
        .find(|row| row.name == name)
        .unwrap()
}

#[test]
fn switches_taken_back_in_a_session_hold_from_the_next_request() {
    let mut session = Session::new(PhoneCapabilities::all());
    let bypass = find("setMode bypass confirmed");
    let allow = find("allow");
    assert!(session.ask(Method::Command, &bypass.body).is_ok());

    session.set(PhoneCapabilities::default());
    assert_eq!(
        session.ask(Method::Command, &bypass.body),
        Err(ApiError::NotAllowed {
            capability: FullAccess
        })
    );
    let start = find("chat.start in bypass confirmed");
    assert_eq!(
        session.ask(Method::StartChat, &start.body),
        Err(ApiError::NotAllowed {
            capability: FullAccess
        })
    );
    assert!(session.computer.calls.is_empty());

    session.set(PhoneCapabilities::default().without(Answer));
    assert_eq!(
        session.ask(Method::Command, &allow.body),
        Err(ApiError::NotAllowed { capability: Answer })
    );
    assert!(session.computer.calls.is_empty());

    // An upload under way is dropped with the switch to send, and stays dropped.
    session.set(PhoneCapabilities::default());
    assert!(
        session
            .ask(Method::BeginImage, &sound(Method::BeginImage))
            .is_ok()
    );
    session.set(PhoneCapabilities::default().without(Send));
    assert_eq!(
        session.ask(Method::ImagePart, &sound(Method::ImagePart)),
        Err(ApiError::NotAllowed { capability: Send })
    );
    session.set(PhoneCapabilities::default());
    assert_eq!(
        session.ask(Method::ImagePart, &sound(Method::ImagePart)),
        Err(ApiError::NotFound {
            what: cm_remote::api::Missing::Upload
        })
    );

    // Without view the streams stop, the accounts go unsaid and a shown conversation is refused.
    assert!(
        session
            .ask(Method::OpenChat, &sound(Method::OpenChat))
            .is_ok()
    );
    session.set(PhoneCapabilities::default().without(View));
    let Ok(ApiResponse::GetComputer(info)) =
        session.ask(Method::GetComputer, &sound(Method::GetComputer))
    else {
        panic!("the description is for any phone");
    };
    assert!(info.accounts.is_empty());
    assert!(!info.capabilities.contains(View));
    assert_eq!(
        session.ask(Method::SetVisible, &json!({ "chat": chat_json() })),
        Err(ApiError::NotAllowed { capability: View })
    );
    assert!(session.ask(Method::SetVisible, &json!({})).is_ok());

    // Given back, they work again at once.
    session.set(PhoneCapabilities::all());
    assert!(session.ask(Method::Command, &bypass.body).is_ok());
    let Ok(ApiResponse::GetComputer(info)) =
        session.ask(Method::GetComputer, &sound(Method::GetComputer))
    else {
        panic!("expected the description");
    };
    assert_eq!(info.accounts.len(), 1);
}

#[test]
fn without_view_nothing_is_sent_or_answered_blind_and_an_upload_is_dropped() {
    let mut session = Session::new(PhoneCapabilities::default());
    let Ok(ApiResponse::BeginImage(upload)) =
        session.ask(Method::BeginImage, &sound(Method::BeginImage))
    else {
        panic!("expected the upload to begin");
    };
    let mut part = sound(Method::ImagePart);
    part["upload"] = json!(upload.upload);

    session.set(PhoneCapabilities::default().without(View));
    let blind = Err(ApiError::NotAllowed { capability: View });
    for name in [
        "send",
        "stop",
        "setMode acceptEdits",
        "allow",
        "deny",
        "question",
        "keep planning",
        "approve the plan, then acceptEdits",
        "chat.start",
        "chat.start in acceptEdits",
    ] {
        let row = find(name);
        assert_eq!(session.ask(row.method, &row.body), blind, "{name}");
        assert!(session.computer.calls.is_empty(), "{name}");
    }
    assert_eq!(session.ask(Method::ImagePart, &part), blind);

    session.set(PhoneCapabilities::default());
    assert_eq!(
        session.ask(Method::ImagePart, &part),
        Err(ApiError::NotFound {
            what: cm_remote::api::Missing::Upload
        })
    );
}

#[test]
fn a_new_conversations_modes_are_marked_for_this_phone_whatever_the_computer_said() {
    let query = json!({ "account": INSTANCE });
    let modes = |granted: PhoneCapabilities| {
        let mut session = Session::new(granted);
        let Ok(ApiResponse::AccountOptions(options)) = session.ask(Method::AccountOptions, &query)
        else {
            panic!("expected the options");
        };
        assert_eq!(options.models.len(), 2);
        options
            .modes
            .into_iter()
            .map(|mode| (mode.id, mode.is_dangerous, mode.is_allowed))
            .collect::<Vec<_>>()
    };
    use PermissionModeId::{AcceptEdits, Auto, Bypass, Default, Plan};
    assert_eq!(
        modes(PhoneCapabilities::default()),
        [
            (Default, false, true),
            (AcceptEdits, false, true),
            (Plan, false, true),
            (Auto, true, false),
            (Bypass, true, false),
        ]
    );
    let with_full_access = modes(PhoneCapabilities::all());
    assert!(
        with_full_access
            .iter()
            .all(|(_, _, is_allowed)| *is_allowed)
    );
    assert_eq!(with_full_access[4], (Bypass, true, true));
}
