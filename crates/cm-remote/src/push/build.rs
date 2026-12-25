//! What one phone's notification says about something that happened, or that it gets none: the
//! computer's whole rule for the content, in one pure function. When to push at all (someone is
//! looking at the conversation, the person sits at the computer, pacing) is the daemon's call
//! before it gets here.

use std::fmt;

use cm_chat_proto::{Card, CardAsk, CardState, CardWords, Provider};

use super::crew::{PushCrew, PushCrewNeed};
use super::envelope::push_collapse_id;
use super::limits::{
    MAX_CARD_ID_LEN, MAX_COMMAND_LEN, MAX_CONVERSATION_TITLE_LEN, MAX_ERROR_LEN,
    MAX_EXPLANATION_LEN, MAX_FALLBACK_LEN, MAX_LINE_LEN, MAX_MEMBER_LEN, MAX_QUESTION_LEN,
    MAX_TOOL_LEN,
};
use super::message::{
    PushActions, PushMessage, PushMessageDetail, PushMessageKind, PushQuota, PushText,
};
use super::words;
use crate::api::{NotificationPrefs, PhoneCapabilities, PhoneCapability, is_quota_kind};
use crate::error::FormatError;
use crate::pairing::ComputerId;
use crate::text::{Text, check_text, cut_text, fit_text};

/// What happened that may be worth a notification. Its texts are taken as they are; they are
/// cleaned and cut here.
#[derive(Clone, Copy)]
pub enum PushTrigger<'a> {
    /// A card began to wait, with its item's id. A permission becomes an approval, questions a
    /// question and a plan a plan review; any other card, and one whose id the format cannot
    /// carry, a plain `NeedsYou`. Nothing comes of a card no longer pending. Its `words` are
    /// for a phone given `codex`: take them off for any other.
    Card { id: &'a str, card: &'a Card },
    /// Claude waits for the person for anything else, such as a dialog in the terminal.
    NeedsYou,
    /// A turn ended; `summary` is one line of what it came to.
    Finished { summary: Option<&'a str> },
    /// A turn failed or Claude stopped running; `reason` is why, in one line. Never a file's
    /// content, an environment variable or a token: name the error, not what it printed.
    Failed { reason: Option<&'a str> },
    /// What an earlier notification with the same collapse tag asked is settled, or the
    /// conversation was seen: take it down. Goes to every phone that got it, whatever its
    /// preferences now.
    Withdraw,
    /// An account reached the limit of its usage window `window` (Claude Code's name, such as
    /// `five_hour`), until `until_millis` when known. The target's title is the account's name,
    /// and its collapse tag the account's and the window's, so that the restoration replaces it.
    /// Nothing comes of a window name the format cannot carry.
    QuotaReached {
        window: &'a str,
        until_millis: Option<u64>,
    },
    /// The account whose limit of `window` was reached may work again.
    QuotaRestored { window: &'a str },
    /// A task of 協作 needs the person; `question` is its member's, when that is what it needs.
    /// The target's title is the task's, its account the worker's (zeros for an agent), and its
    /// collapse tag the task's.
    CrewTask {
        project: &'a str,
        goal: &'a str,
        task: &'a str,
        member: &'a str,
        need: PushCrewNeed,
        question: Option<&'a str>,
    },
    /// A goal of 協作 itself waits for the person. The target's title is the goal's.
    CrewGoal {
        project: &'a str,
        goal: &'a str,
        need: PushCrewNeed,
    },
    /// A worker of 協作 cannot work at all. The target's title is its name.
    CrewWorker { need: PushCrewNeed },
    /// 駕駛員 finished the turn that read the person's message; `summary` is one line of it.
    CrewReply {
        project: &'a str,
        goal: &'a str,
        summary: Option<&'a str>,
    },
}

/// Which phone a notification goes to, and what it is about.
#[derive(Clone, Copy)]
pub struct PushTarget<'a> {
    pub computer: ComputerId,
    /// The account's UUID.
    pub account: [u8; 16],
    /// The conversation's: Claude Code's session id as a UUID. A card's notification needs it.
    pub conversation: Option<[u8; 16]>,
    /// Whose agent it is about; for the phone, which words it so.
    pub provider: Provider,
    /// The conversation's title.
    pub title: &'a str,
    /// Names this conversation's (or this account's) notifications among the computer's, keyed
    /// so that nobody else can tell which: see [`push_collapse_id`](crate::push_collapse_id).
    pub collapse_tag: &'a str,
    pub created_at_millis: u64,
    /// This phone's switches. Without [`View`](PhoneCapability::View) it gets nothing but
    /// withdrawals; without [`Answer`](PhoneCapability::Answer) no notification offers 允許 or
    /// 拒絕.
    pub capabilities: &'a PhoneCapabilities,
}

impl PushMessage {
    /// The notification `trigger` makes for the phone `target` names, or `None` when it gets
    /// none: its preferences turn the kind off, it may not view conversations, or nothing waits
    /// any more.
    ///
    /// With `prefs.is_detailed` off the message carries no [`detail`](Self::detail) and so never
    /// offers 允許; 拒絕 stays. 允許 also needs the whole command uncut and a card the chat
    /// contract lets a phone answer. `fallback` words the line for a phone that cannot word the
    /// kind itself, in `prefs.language`, from the message as built (detail only if allowed); its
    /// line is cleaned and cut here. It is not called for a withdrawal.
    ///
    /// What the card says of its detail by codes comes along where there is room for it
    /// ([`words`](Self::words)), and 允許 with it: nobody is to allow what their phone could not
    /// say in their language.
    ///
    /// Fails only when the collapse tag is not one the format takes.
    pub fn build(
        trigger: PushTrigger<'_>,
        target: &PushTarget<'_>,
        prefs: &NotificationPrefs,
        fallback: impl FnOnce(&PushMessage, &str) -> String,
    ) -> Result<Option<Self>, FormatError> {
        let mut message = Self {
            kind: PushMessageKind::Withdraw,
            computer: target.computer,
            account: target.account,
            conversation: target.conversation,
            provider: target.provider,
            card: None,
            title: PushText::default(),
            detail: None,
            words: Vec::new(),
            quota: None,
            crew: None,
            actions: PushActions::NONE,
            fallback: String::new(),
            collapse_id: push_collapse_id(&target.computer, target.collapse_tag)?,
            created_at_millis: target.created_at_millis,
        };
        if matches!(trigger, PushTrigger::Withdraw) {
            return Ok(Some(message));
        }
        if !target.capabilities.contains(PhoneCapability::View) {
            return Ok(None);
        }
        let Some(about) = About::of(trigger, target.conversation.is_some()) else {
            return Ok(None);
        };
        if about
            .kind
            .preference()
            .is_some_and(|kind| !prefs.wants(kind))
        {
            return Ok(None);
        }
        message.kind = about.kind;
        message.card = about.card;
        message.quota = about.quota;
        message.crew = about.crew;
        message.title = cut(target.title, MAX_CONVERSATION_TITLE_LEN);
        if prefs.is_detailed {
            message.detail = about.detail;
        }
        let words = words::of_card(about.words, message.detail.as_ref());
        let is_said_by_codes = words.is_some();
        message.words = words.unwrap_or_default();
        if about.is_answerable && target.capabilities.contains(PhoneCapability::Answer) {
            message.actions = message.ceiling();
            message.actions.allow &= is_said_by_codes;
        }
        message.fallback = fit_text(&fallback(&message, &prefs.language), MAX_FALLBACK_LEN);
        if !message.has_room() {
            message.words.clear();
            message.actions.allow = false;
        }
        Ok(Some(message))
    }
}

/// What a trigger amounts to, before the preferences and the switches have their say.
struct About<'a> {
    kind: PushMessageKind,
    card: Option<String>,
    detail: Option<PushMessageDetail>,
    words: &'a [CardWords],
    quota: Option<PushQuota>,
    crew: Option<PushCrew>,
    is_answerable: bool,
}

impl<'a> About<'a> {
    fn of(trigger: PushTrigger<'a>, has_conversation: bool) -> Option<Self> {
        match trigger {
            PushTrigger::Card { id, card } => Self::of_card(id, card, has_conversation),
            PushTrigger::NeedsYou => Some(Self::plain(PushMessageKind::NeedsYou, None)),
            PushTrigger::Finished { summary } => Some(Self::plain(
                PushMessageKind::Finished,
                said(summary, MAX_LINE_LEN).map(|text| PushMessageDetail::Line { text }),
            )),
            PushTrigger::Failed { reason } => Some(Self::plain(
                PushMessageKind::Failed,
                said(reason, MAX_ERROR_LEN).map(|reason| PushMessageDetail::Error { reason }),
            )),
            PushTrigger::QuotaReached {
                window,
                until_millis,
            } => Self::quota(PushMessageKind::QuotaReached, window, until_millis),
            PushTrigger::QuotaRestored { window } => {
                Self::quota(PushMessageKind::QuotaRestored, window, None)
            }
            PushTrigger::CrewTask {
                project,
                goal,
                task,
                member,
                need,
                question,
            } => {
                let member = cut(member, MAX_MEMBER_LEN);
                let crew = PushCrew::of(
                    Some(project),
                    Some(goal),
                    Some(task),
                    Some(member),
                    Some(need),
                );
                let detail = said(question, MAX_QUESTION_LEN)
                    .map(|first| PushMessageDetail::Question { count: 1, first });
                Some(Self::crew(PushMessageKind::CrewTask, crew, detail))
            }
            PushTrigger::CrewGoal {
                project,
                goal,
                need,
            } => {
                let crew = PushCrew::of(Some(project), Some(goal), None, None, Some(need));
                Some(Self::crew(PushMessageKind::CrewGoal, crew, None))
            }
            PushTrigger::CrewWorker { need } => {
                let crew = PushCrew::of(None, None, None, None, Some(need));
                Some(Self::crew(PushMessageKind::CrewWorker, crew, None))
            }
            PushTrigger::CrewReply {
                project,
                goal,
                summary,
            } => {
                let crew = PushCrew::of(Some(project), Some(goal), None, None, None);
                let detail =
                    said(summary, MAX_LINE_LEN).map(|text| PushMessageDetail::Line { text });
                Some(Self::crew(PushMessageKind::CrewReply, crew, detail))
            }
            PushTrigger::Withdraw => None,
        }
    }

    fn crew(kind: PushMessageKind, crew: PushCrew, detail: Option<PushMessageDetail>) -> Self {
        Self {
            crew: Some(crew),
            ..Self::plain(kind, detail)
        }
    }

    fn quota(kind: PushMessageKind, window: &str, until_millis: Option<u64>) -> Option<Self> {
        is_quota_kind(window).then(|| Self {
            quota: Some(PushQuota::new(window, until_millis)),
            ..Self::plain(kind, None)
        })
    }

    fn of_card(id: &str, card: &'a Card, has_conversation: bool) -> Option<Self> {
        if !matches!(card.state, CardState::Pending) {
            return None;
        }
        let names_card = has_conversation
            && check_text(id, Text::Identifier, MAX_CARD_ID_LEN, "the card").is_ok();
        let with_card = |kind, detail, is_answerable| Self {
            kind,
            card: Some(id.to_owned()),
            detail,
            words: &card.words,
            quota: None,
            crew: None,
            is_answerable,
        };
        Some(match &card.ask {
            _ if !names_card => Self::plain(PushMessageKind::NeedsYou, None),
            CardAsk::Permission {
                tool,
                subject,
                description,
                detail,
                detail_total,
                ..
            } => with_card(
                PushMessageKind::Approval,
                approved(subject, detail.as_deref(), detail_total.is_some()).map(|command| {
                    PushMessageDetail::Command {
                        tool: exact(tool, MAX_TOOL_LEN),
                        command,
                        explanation: description
                            .as_deref()
                            .map(|explanation| cut(explanation, MAX_EXPLANATION_LEN))
                            .unwrap_or_default(),
                    }
                }),
                card.ask.is_answerable_away(),
            ),
            CardAsk::Question { questions, .. } => with_card(
                PushMessageKind::Question,
                questions.first().and_then(|first| {
                    said(Some(&first.text), MAX_QUESTION_LEN).map(|first| {
                        PushMessageDetail::Question {
                            count: u8::try_from(questions.len()).unwrap_or(u8::MAX),
                            first,
                        }
                    })
                }),
                false,
            ),
            CardAsk::PlanReview { .. } => with_card(PushMessageKind::PlanReview, None, false),
            // A sub-session's, or a card this version does not know: only the computer answers.
            CardAsk::SubSession { .. } | CardAsk::Unknown => {
                Self::plain(PushMessageKind::NeedsYou, None)
            }
        })
    }

    fn plain(kind: PushMessageKind, detail: Option<PushMessageDetail>) -> Self {
        Self {
            kind,
            card: None,
            detail,
            words: &[],
            quota: None,
            crew: None,
            is_answerable: false,
        }
    }
}

fn cut(text: &str, limit: usize) -> PushText {
    let (text, is_cut) = cut_text(text, limit);
    PushText { text, is_cut }
}

/// What an approval says would run, from everything the call was given (`detail`), never from
/// the card's one-line `subject`, which shortens paths to a file name and addresses to a host.
/// It reads as whole only when that is one line that fits and that cleaning leaves exactly as
/// it is; otherwise it is the first line, marked cut, so 允許 is never offered beside less than
/// it approves. A card without its input says its subject, marked cut too.
fn approved(subject: &str, detail: Option<&str>, is_detail_cut: bool) -> Option<PushText> {
    let first = detail
        .map(|whole| {
            let first = whole.split('\n').next().unwrap_or_default();
            let shown = exact(first, MAX_COMMAND_LEN);
            PushText {
                is_cut: shown.is_cut || is_detail_cut || first.len() != whole.len(),
                ..shown
            }
        })
        .filter(|first| !first.text.is_empty());
    first.or_else(|| {
        said(Some(subject), MAX_COMMAND_LEN).map(|text| PushText {
            is_cut: true,
            ..text
        })
    })
}

/// `text` as [`cut`] fits it, marked cut whenever what is shown differs from it at all: cleaning
/// or trimming changed it, or it was longer.
fn exact(text: &str, limit: usize) -> PushText {
    let shown = cut(text, limit);
    PushText {
        is_cut: shown.is_cut || shown.text != text,
        ..shown
    }
}

/// `None` when nothing visible is left of it.
fn said(text: Option<&str>, limit: usize) -> Option<PushText> {
    text.map(|text| cut(text, limit))
        .filter(|text| !text.text.is_empty())
}

impl fmt::Debug for PushTrigger<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Card { .. } => "Card(..)",
            Self::NeedsYou => "NeedsYou",
            Self::Finished { .. } => "Finished(..)",
            Self::Failed { .. } => "Failed(..)",
            Self::Withdraw => "Withdraw",
            Self::QuotaReached { .. } => "QuotaReached(..)",
            Self::QuotaRestored { .. } => "QuotaRestored(..)",
            Self::CrewTask { .. } => "CrewTask(..)",
            Self::CrewGoal { .. } => "CrewGoal(..)",
            Self::CrewWorker { .. } => "CrewWorker(..)",
            Self::CrewReply { .. } => "CrewReply(..)",
        })
    }
}

impl fmt::Debug for PushTarget<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PushTarget")
            .field("computer", &self.computer)
            .field("created_at_millis", &self.created_at_millis)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
#[path = "build_tests.rs"]
mod tests;
