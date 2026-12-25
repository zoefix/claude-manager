//! What the desktop's `newsLines.ts` makes of the same news, as `newsLines.json` writes it.

use cm_crew_news::{
    Files, Kept, Label, Part, PassUp, Rest, Role, RuleDecision, Said, Standing, StopReason,
    VerifyStep, Window,
};
use serde_json::{Map, Value, json};

fn object(kind: &str, fields: Vec<(&str, Option<Value>)>) -> Value {
    let mut object = Map::new();
    object.insert("kind".into(), kind.into());
    for (key, value) in fields {
        if let Some(value) = value {
            object.insert(key.into(), value);
        }
    }
    Value::Object(object)
}

fn some(value: impl Into<Value>) -> Option<Value> {
    Some(value.into())
}

fn rest(rest: &Rest) -> Vec<(&'static str, Option<Value>)> {
    vec![
        ("worker", some(rest.worker.as_str())),
        ("members", some(rest.members.clone())),
        ("family", rest.family.clone().map(Value::from)),
        ("others", rest.others.clone().map(Value::from)),
        ("count", some(rest.count)),
    ]
}

pub fn window_name(window: Window) -> &'static str {
    match window {
        Window::FiveHour => "five_hour",
        Window::Weekly => "weekly",
    }
}

fn window(window: Window) -> Option<Value> {
    some(window_name(window))
}

pub fn standing(how: Standing) -> &'static str {
    match how {
        Standing::Done => "done",
        Standing::Unverified => "unverified",
        Standing::WaitingExternal => "waiting_external",
        Standing::NeedsDecision => "needs_decision",
        Standing::Failed => "failed",
    }
}

pub fn reason(reason: StopReason) -> &'static str {
    match reason {
        StopReason::Quiet => "quiet",
        StopReason::Exited => "exited",
        StopReason::Error => "error",
        StopReason::Refused => "refused",
        StopReason::CannotStart => "cannot_start",
        StopReason::ByYou => "by_you",
        StopReason::Update => "update",
        StopReason::Other => "other",
    }
}

pub fn kept(why: Kept) -> &'static str {
    match why {
        Kept::Rounds => "rounds",
        Kept::Gone => "gone",
        Kept::Unavailable => "unavailable",
        Kept::Failed => "failed",
    }
}

/// What `newsLines.ts` makes of the same news (`NewsSaid`).
pub fn said_json(said: &Said) -> Value {
    let titled = |kind, title: &str| object(kind, vec![("title", some(title))]);
    let counted = |kind, title: &str, count: u32| {
        object(kind, vec![("title", some(title)), ("count", some(count))])
    };
    let of_member = |kind, member: &str, title: &str| {
        object(kind, vec![("member", some(member)), ("title", some(title))])
    };
    match said {
        Said::Question { member, title } => of_member("question", member, title),
        Said::Approval { member, title } => of_member("approval", member, title),
        Said::ApprovalSame { member, title } => of_member("approvalSame", member, title),
        Said::Done {
            how,
            member,
            title,
            variant,
            verdict,
        } => object(
            "done",
            vec![
                ("how", some(standing(*how))),
                ("member", some(member.as_str())),
                ("title", some(title.as_str())),
                ("variant", variant.map(|variant| variant.number.into())),
                ("of", variant.map(|variant| variant.of.into())),
                (
                    "verdict",
                    verdict.as_ref().map(|v| v.verdict.as_str().into()),
                ),
                ("comments", verdict.as_ref().map(|v| v.comments.into())),
            ],
        ),
        Said::Stopped {
            reason: why,
            member,
            title,
        } => object(
            "stopped",
            vec![
                ("reason", some(reason(*why))),
                ("member", some(member.as_str())),
                ("title", some(title.as_str())),
            ],
        ),
        Said::StoppedByPlugin {
            plugin,
            member,
            title,
        } => object(
            "stoppedByPlugin",
            vec![
                ("plugin", some(plugin.as_str())),
                ("member", some(member.as_str())),
                ("title", some(title.as_str())),
            ],
        ),
        Said::StuckGone { title, member } => of_member("stuckGone", member, title),
        Said::StuckDiscarded { title, count } => counted("stuckDiscarded", title, *count),
        Said::Resting { rest: of, until } => {
            let mut fields = rest(of);
            fields.push(("until", some(until.as_str())));
            object("resting", fields)
        }
        Said::RestingUnknown { rest: of } => object("restingUnknown", rest(of)),
        Said::Unavailable { rest: of } => object("unavailable", rest(of)),
        Said::MemberBack { rest: of } => object("memberBack", rest(of)),
        Said::LineupApplied { cards } => {
            object("lineupApplied", vec![("cards", some(cards.join(", ")))])
        }
        Said::LineupDismissed => object("lineupDismissed", Vec::new()),
        Said::Paused => object("paused", Vec::new()),
        Said::Resumed => object("resumed", Vec::new()),
        Said::PausedByPlugin { plugin } => {
            object("pausedByPlugin", vec![("plugin", some(plugin.as_str()))])
        }
        Said::ResumedByPlugin { plugin } => {
            object("resumedByPlugin", vec![("plugin", some(plugin.as_str()))])
        }
        Said::MovedIn { title, count } => counted("movedIn", title, *count),
        Said::JobExited { code } => object("jobExited", vec![("code", some(*code))]),
        Said::JobStopped => object("jobStopped", Vec::new()),
        Said::JobUnknown => object("jobUnknown", Vec::new()),
        Said::WatchMet => object("watchMet", Vec::new()),
        Said::WatchCancelled => object("watchCancelled", Vec::new()),
        Said::WatchCancelledByPlugin { plugin } => object(
            "watchCancelledByPlugin",
            vec![("plugin", some(plugin.as_str()))],
        ),
        Said::WatchMissed => object("watchMissed", Vec::new()),
        Said::WatchAgain { count } => object("watchAgain", vec![("count", some(*count))]),
        Said::WatchEnded { count } => object("watchEnded", vec![("count", some(*count))]),
        Said::HandInMerged { title, commit } => object(
            "handInMerged",
            vec![
                ("title", some(title.as_str())),
                ("commit", commit.clone().map(Value::from)),
            ],
        ),
        Said::HandInRejected { title } => titled("handInRejected", title),
        Said::HandInReturned {
            title,
            member,
            round,
            of,
        } => object(
            "handInReturned",
            vec![
                ("title", some(title.as_str())),
                ("member", some(member.as_str())),
                ("round", some(*round)),
                ("of", some(*of)),
            ],
        ),
        Said::HandInKept {
            title,
            member,
            why,
            times,
        } => object(
            "handInKept",
            vec![
                ("title", some(title.as_str())),
                ("member", some(member.as_str())),
                ("why", some(kept(*why))),
                ("times", times.map(Value::from)),
            ],
        ),
        Said::HandInWithdrawn { title } => titled("handInWithdrawn", title),
        Said::HandInWaits { title } => titled("handInWaits", title),
        Said::Review { title } => titled("review", title),
        Said::Silent {
            member,
            title,
            minutes,
        } => object(
            "silent",
            vec![
                ("member", some(member.as_str())),
                ("title", some(title.as_str())),
                ("minutes", some(*minutes)),
            ],
        ),
        Said::Quota {
            worker,
            members,
            percent,
            window: which,
            resets,
            is_held,
        } => object(
            "quota",
            vec![
                ("worker", some(worker.as_str())),
                ("members", some(members.clone())),
                ("percent", some(*percent)),
                ("window", window(*which)),
                ("resets", resets.clone().map(Value::from)),
                ("isHeld", some(*is_held)),
            ],
        ),
        Said::QuotaRunsOut {
            worker,
            members,
            window: which,
            window_name,
            runs_out_at,
            resets,
            room,
        } => object(
            "quotaRunsOut",
            vec![
                ("worker", some(worker.as_str())),
                ("members", some(members.clone())),
                ("window", window(*which)),
                ("windowName", window_name.clone().map(Value::from)),
                ("runsOutAt", some(runs_out_at.as_str())),
                ("resets", resets.clone().map(Value::from)),
                ("room", room.clone().map(Value::from)),
            ],
        ),
        Said::VariantsMerged { title, count } => counted("variantsMerged", title, *count),
        Said::VariantsSettled { title, count } => counted("variantsSettled", title, *count),
        Said::OutsideScope { member, title } => of_member("outsideScope", member, title),
        Said::ChatsBusy { count } => object("chatsBusy", vec![("count", some(*count))]),
        Said::UserAnswered => object("userAnswered", Vec::new()),
        Said::UserDismissed => object("userDismissed", Vec::new()),
        Said::DisksLow => object("disksLow", Vec::new()),
        Said::BoardQuestion {
            member,
            role,
            why,
            meant_for,
            is_from_text,
        } => object(
            "boardQuestion",
            vec![
                ("member", some(member.as_str())),
                ("role", role.map(role_name).map(Value::from)),
                ("why", some(pass_up(*why))),
                ("meantFor", meant_for.clone().map(Value::from)),
                ("fromText", is_from_text.then_some(Value::from(true))),
            ],
        ),
        Said::BoardPost {
            member,
            role,
            is_from_text,
            left,
        } => object(
            "boardPost",
            vec![
                ("member", some(member.as_str())),
                ("role", role.map(role_name).map(Value::from)),
                ("left", left.map(Value::from)),
                ("fromText", is_from_text.then_some(Value::from(true))),
            ],
        ),
        Said::Verify {
            step,
            verifier,
            title,
            member,
            round,
        } => object(
            "verify",
            vec![
                ("step", some(verify_step(*step))),
                ("verifier", some(verifier.as_str())),
                ("title", some(title.as_str())),
                ("member", member.clone().map(Value::from)),
                ("round", round.map(Value::from)),
            ],
        ),
        Said::NoProgress {
            member,
            title,
            turns,
        } => object(
            "noProgress",
            vec![
                ("member", some(member.as_str())),
                ("title", some(title.as_str())),
                ("turns", some(*turns)),
            ],
        ),
        Said::BoardSettled { names, count } => object(
            "boardSettled",
            vec![("names", some(names.clone())), ("count", some(*count))],
        ),
        Said::BoardBraked { turns, until } => object(
            "boardBraked",
            vec![("turns", some(*turns)), ("until", some(until.as_str()))],
        ),
        Said::BoardLine => object("boardLine", Vec::new()),
        Said::BoardAnswered { member, role } => object(
            "boardAnswered",
            vec![
                ("member", some(member.as_str())),
                ("role", role.map(role_name).map(Value::from)),
            ],
        ),
        Said::BoardMerged { title, count } => counted("boardMerged", title, *count),
        Said::BoardLanded { goal, into, count } => object(
            "boardLanded",
            vec![
                ("goal", some(goal.as_str())),
                ("into", some(into.as_str())),
                ("count", some(*count)),
            ],
        ),
        Said::BoardOverlap { one, other, files } => {
            let mut fields = vec![("one", some(one.as_str())), ("other", some(other.as_str()))];
            fields.extend(files_of(files));
            object("boardOverlap", fields)
        }
        Said::PostMerged {
            title,
            branch,
            files,
        } => {
            let mut fields = vec![
                ("title", some(title.as_str())),
                ("branch", some(branch.as_str())),
            ];
            fields.extend(files_of(files));
            object("postMerged", fields)
        }
        Said::PostGoalMerged { title } => titled("postGoalMerged", title),
        Said::PostLanded { goal, into, files } => {
            let mut fields = vec![("goal", some(goal.as_str())), ("into", some(into.as_str()))];
            fields.extend(files_of(files));
            object("postLanded", fields)
        }
        Said::PostOverlap { one, other, files } => {
            let mut fields = vec![("one", some(one.as_str())), ("other", some(other.as_str()))];
            fields.extend(files_of(files));
            object("postOverlap", fields)
        }
        Said::PostHandoff { title } => titled("postHandoff", title),
        Said::ReviewVerdict {
            reviewer,
            title,
            verdict,
            round,
        } => object(
            "reviewVerdict",
            vec![
                ("reviewer", some(reviewer.as_str())),
                ("title", some(title.as_str())),
                ("verdict", verdict.clone().map(Value::from)),
                ("round", some(*round)),
            ],
        ),
        Said::ReviewSentBack {
            title,
            comments,
            reviewer,
            round,
        } => object(
            "reviewSentBack",
            vec![
                ("title", some(title.as_str())),
                ("comments", some(*comments)),
                ("reviewer", some(reviewer.as_str())),
                ("round", some(*round)),
            ],
        ),
        Said::ReviewNote {
            title,
            reviewer,
            round,
        } => reviewed("reviewNote", title, reviewer, Some(*round)),
        Said::ReviewFixed {
            title,
            reviewer,
            round,
        } => reviewed("reviewFixed", title, reviewer, Some(*round)),
        Said::ReviewRoundsOver { title, reviewer } => {
            reviewed("reviewRoundsOver", title, reviewer, None)
        }
        Said::Merges {
            merged,
            count,
            is_rest,
        } => object(
            "merges",
            vec![
                ("merged", some(*merged)),
                ("count", some(*count)),
                ("isRest", some(*is_rest)),
            ],
        ),
        Said::RuleDecided { rule, decision } => object(
            "ruleDecided",
            vec![
                ("rule", some(rule.as_str())),
                (
                    "decision",
                    some(match decision {
                        RuleDecision::Confirmed => "confirmed",
                        RuleDecision::Declined => "declined",
                        RuleDecision::Revoked => "revoked",
                    }),
                ),
            ],
        ),
        Said::NextAccount {
            title,
            worker,
            members,
            to,
            to_members,
            is_nearly,
        } => object(
            "nextAccount",
            vec![
                ("title", some(title.as_str())),
                ("worker", some(worker.as_str())),
                ("members", some(members.clone())),
                ("to", some(to.as_str())),
                ("toMembers", some(to_members.clone())),
                ("isNearly", some(*is_nearly)),
            ],
        ),
    }
}

fn files_of(files: &Files) -> Vec<(&'static str, Option<Value>)> {
    vec![
        ("files", some(files.names.clone())),
        ("moreFiles", (files.more > 0).then(|| files.more.into())),
    ]
}

fn reviewed(kind: &str, title: &str, reviewer: &str, round: Option<u32>) -> Value {
    object(
        kind,
        vec![
            ("title", some(title)),
            ("reviewer", some(reviewer)),
            ("round", round.map(Value::from)),
        ],
    )
}

fn verify_step(step: VerifyStep) -> &'static str {
    match step {
        VerifyStep::Started => "started",
        VerifyStep::Waiting => "waiting",
        VerifyStep::Passed => "passed",
        VerifyStep::SentBack => "sent_back",
        VerifyStep::ToLead => "to_lead",
    }
}

fn role_name(role: Role) -> &'static str {
    match role {
        Role::You => "you",
        Role::Pilot => "pilot",
        Role::System => "system",
    }
}

pub fn pass_up(why: PassUp) -> &'static str {
    match why {
        PassUp::Named => "named",
        PassUp::CannotAnswer => "cannot_answer",
        PassUp::Unanswered => "unanswered",
        PassUp::Withdrawn => "withdrawn",
        PassUp::TooLong => "too_long",
        PassUp::LeadOnly => "lead_only",
        PassUp::ByYou => "by_you",
    }
}

fn label(label: Label) -> &'static str {
    match label {
        Label::Question => "question",
        Label::Options => "options",
        Label::Command => "command",
        Label::Why => "why",
        Label::Conclusion => "conclusion",
        Label::ForLead => "forLead",
        Label::ForBoss => "forBoss",
        Label::Report => "report",
        Label::Detail => "detail",
        Label::LastLines => "lastLines",
        Label::Watched => "watched",
        Label::Seen => "seen",
        Label::Note => "note",
        Label::SentTo => "sentTo",
        Label::NotSent => "notSent",
        Label::Step => "step",
        Label::Files => "files",
        Label::Reason => "reason",
        Label::Answer => "answer",
        Label::Summary => "summary",
        Label::Disks => "disks",
        Label::Paths => "paths",
        Label::Post => "post",
        Label::ScriptNew => "scriptNew",
        Label::ScriptSame => "scriptSame",
        Label::ScriptChanged => "scriptChanged",
        Label::ScriptLines => "scriptLines",
        Label::Changes => "changes",
        Label::Rule => "rule",
    }
}

pub fn parts_json(parts: &[Part]) -> Value {
    parts
        .iter()
        .map(|part| json!({ "label": part.label.map(label), "text": part.text }))
        .collect()
}
