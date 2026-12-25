//! Cards from the bridge's `permission` requests, and answers back to it (`protocol.md`, 對照表:
//! `permission` → `Card(Pending)` → `InTerminal`／`Cancelled`／`Settled`; `Answer` → `answer`).
//! A card that expired moved to the terminal by itself, even one answered here that the bridge
//! never took.

use cm_chat_proto::limits::{self, MAX_PLAN_BYTES, MAX_TOOL_INPUT_BYTES};
use cm_chat_proto::{
    Card, CardAnswer, CardAsk, CardState, ChatNeed, OptionKind, OptionScope, Overruled,
    PermissionDecision, PermissionModeId, PermissionOption, PlanDecision, Question, QuestionAnswer,
    QuestionOption,
};
use serde_json::{Map, Value};

use super::cut::cut_input;
use super::label::answer_label;
use super::tool::tool_target;
use crate::wire::{
    AttentionReason, BridgeCommand, CancelReason, Decision, Destination, PermissionRequest,
    PermissionSuggestion, RequestKind, RuleBehavior, SettledOutcome,
};

/// The modes a plan's work may go on in once approved: never full access.
pub const PLAN_FOLLOW_MODES: [PermissionModeId; 3] = [
    PermissionModeId::Auto,
    PermissionModeId::AcceptEdits,
    PermissionModeId::Default,
];

/// Modes a suggestion may switch to: what the mode menu can show.
const OFFERED_MODES: [&str; 4] = ["acceptEdits", "auto", "plan", "default"];
/// Fields shown first, as they are, before the rest of what a call was given.
const LEAD_FIELDS: [&str; 4] = ["command", "file_path", "url", "path"];

/// The id of the item that holds the card for bridge request `id`.
pub fn card_item_id(id: &str) -> String {
    format!("request-{id}")
}

/// The card a request asks for, waiting. A sub-session's waits too: the daemon's sub-session rules
/// answer it, at once or when the person does.
pub fn pending_card(request: &PermissionRequest) -> Option<Card> {
    let ask = match request.kind {
        RequestKind::Permission => permission_ask(request),
        RequestKind::Question => CardAsk::Question {
            questions: questions_of(request.input.as_ref())
                .into_iter()
                .map(|(question, _)| question)
                .collect(),
            is_in_passing: false,
        },
        RequestKind::Plan => plan_ask(request.input.as_ref()),
        RequestKind::Session => super::sub_session_ask(request.input.as_ref()),
    };
    Some(Card {
        ask,
        state: CardState::Pending,
        words: Vec::new(),
    })
}

fn permission_ask(request: &PermissionRequest) -> CardAsk {
    let input = request.input.as_ref();
    let description = input
        .and_then(|input| input.get("description"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(|text| limits::cut_chars(text, limits::MAX_OTHER_CHARS).to_owned());
    let cut = input.and_then(cut_input);
    let detail = match &cut {
        Some(cut) => Some(cut.head.to_owned()),
        None => input.and_then(full_input),
    }
    .map(|text| limits::bound_text(&text, MAX_TOOL_INPUT_BYTES, usize::MAX));
    // What the plugin cut is never the whole, however little of it there is: only the desktop,
    // with the terminal beside it, may answer it.
    let detail_total = match (&cut, &detail) {
        (Some(cut), Some(held)) if cut.is_cut => Some(cut.total_beyond(held)),
        _ => detail.as_ref().and_then(|detail| detail.total),
    };
    CardAsk::Permission {
        tool: request.tool.clone(),
        subject: input
            .and_then(tool_target)
            .map(|target| limits::one_line(&target.short))
            .unwrap_or_default(),
        description,
        options: offered_options(&request.suggestions),
        detail_total,
        detail: detail.map(|detail| detail.text),
    }
}

/// Everything the call was given, as the desktop's card shows it: the command or path as such,
/// the other fields under it.
fn full_input(input: &Value) -> Option<String> {
    let Some(fields) = input.as_object() else {
        return (!input.is_null()).then(|| pretty(input));
    };
    let is_lead = |key: &str| {
        fields
            .get(key)
            .and_then(Value::as_str)
            .is_some_and(|text| !text.is_empty())
    };
    let lead = LEAD_FIELDS.into_iter().find(|key| is_lead(key));
    let rest: Vec<String> = fields
        .iter()
        .filter(|(key, _)| key.as_str() != "description" && Some(key.as_str()) != lead)
        .map(|(key, value)| match value {
            Value::String(text) => format!("{key}: {text}"),
            other => format!("{key}: {}", pretty(other)),
        })
        .collect();
    let lead = lead
        .and_then(|key| fields.get(key))
        .and_then(Value::as_str)
        .unwrap_or_default();
    let rest = rest.join("\n");
    let parts: Vec<&str> = [lead, &rest]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect();
    (!parts.is_empty()).then(|| parts.join("\n\n"))
}

fn pretty(value: &Value) -> String {
    serde_json::to_string_pretty(value).unwrap_or_default()
}

/// The CLI's suggestions this app can state exactly, in its order; each names its index.
pub fn offered_options(suggestions: &[Option<PermissionSuggestion>]) -> Vec<PermissionOption> {
    suggestions
        .iter()
        .enumerate()
        .filter_map(|(index, suggestion)| {
            let suggestion = suggestion.as_ref()?;
            let scope = match suggestion.destination() {
                Destination::Session => OptionScope::Session,
                Destination::LocalSettings => OptionScope::Local,
                Destination::ProjectSettings => OptionScope::Project,
                Destination::UserSettings => OptionScope::User,
                Destination::CliArg => return None,
            };
            let (kind, subjects) = match suggestion {
                PermissionSuggestion::AddRules {
                    rules,
                    behavior: RuleBehavior::Allow,
                    ..
                } => (
                    OptionKind::Rule,
                    rules.iter().map(|rule| rule.text()).collect(),
                ),
                PermissionSuggestion::SetMode { mode, .. }
                    if scope == OptionScope::Session && OFFERED_MODES.contains(&mode.as_str()) =>
                {
                    (OptionKind::Mode, vec![mode.clone()])
                }
                PermissionSuggestion::AddDirectories { directories, .. } => {
                    (OptionKind::Directory, directories.clone())
                }
                _ => return None,
            };
            Some(PermissionOption {
                index: u8::try_from(index).ok()?,
                kind,
                scope,
                subjects,
            })
        })
        .collect()
}

/// The questions of an `AskUserQuestion` input, each with its text as the CLI keys it.
fn questions_of(input: Option<&Value>) -> Vec<(Question, String)> {
    let list = input
        .and_then(|input| input.get("questions"))
        .and_then(Value::as_array);
    list.into_iter()
        .flatten()
        .filter_map(|entry| {
            let text = entry.get("question")?.as_str()?;
            let options = entry.get("options")?.as_array()?;
            let question = Question {
                text: limits::cut_bytes(text, limits::MAX_TOOL_STRING_BYTES).to_owned(),
                header: entry
                    .get("header")
                    .and_then(Value::as_str)
                    .map(limits::one_line)
                    .filter(|header| !header.is_empty()),
                options: options
                    .iter()
                    .filter_map(|option| {
                        Some(QuestionOption {
                            label: option.get("label")?.as_str()?.to_owned(),
                            description: option.get("description").and_then(Value::as_str).map(
                                |text| {
                                    limits::cut_bytes(text, limits::MAX_TOOL_STRING_BYTES)
                                        .to_owned()
                                },
                            ),
                        })
                    })
                    .collect(),
                is_multi: entry.get("multiSelect").and_then(Value::as_bool) == Some(true),
                is_secret: false,
            };
            Some((question, text.to_owned()))
        })
        .collect()
}

fn plan_ask(input: Option<&Value>) -> CardAsk {
    // A plan the plugin cut is shown as what came of it, and never as the whole.
    if let Some(cut) = input.and_then(cut_input).filter(|cut| cut.is_cut) {
        let bounded = limits::bound_text(cut.head, MAX_PLAN_BYTES, limits::MAX_ASSISTANT_BYTES);
        return CardAsk::PlanReview {
            plan_total: Some(cut.total_beyond(&bounded)),
            plan: bounded.text,
            then: PLAN_FOLLOW_MODES.to_vec(),
        };
    }
    let plan = input
        .and_then(|input| input.get("plan"))
        .and_then(Value::as_str)
        .filter(|plan| !plan.trim().is_empty())
        .unwrap_or_default();
    let bounded = limits::bound_text(plan, MAX_PLAN_BYTES, limits::MAX_ASSISTANT_BYTES);
    CardAsk::PlanReview {
        plan: bounded.text,
        plan_total: bounded.total,
        then: PLAN_FOLLOW_MODES.to_vec(),
    }
}

/// What a waiting card makes the conversation need.
pub fn need_of(ask: &CardAsk) -> Option<ChatNeed> {
    match ask {
        CardAsk::Permission { tool, subject, .. } => Some(ChatNeed::Approval {
            tool: tool.clone(),
            subject: subject.clone(),
        }),
        CardAsk::Question { questions, .. } => Some(ChatNeed::Questions {
            count: u8::try_from(questions.len()).unwrap_or(u8::MAX),
        }),
        CardAsk::PlanReview { .. } => Some(ChatNeed::PlanReview),
        CardAsk::SubSession { .. } | CardAsk::Unknown => None,
    }
}

/// `permission_cancel`: withdrawn by a stop, or handed to the terminal, by itself when it
/// expired.
pub fn cancelled_state(reason: CancelReason) -> CardState {
    match reason {
        CancelReason::Aborted => CardState::Cancelled,
        CancelReason::Expired => CardState::InTerminal { is_expired: true },
        CancelReason::Terminal => CardState::InTerminal { is_expired: false },
    }
}

/// What the terminal waits for once a card of this ask moved there.
pub fn attention_of(ask: &CardAsk) -> Option<AttentionReason> {
    match ask {
        CardAsk::Permission { .. } => Some(AttentionReason::Permission),
        CardAsk::Question { .. } => Some(AttentionReason::Question),
        CardAsk::PlanReview { .. } => Some(AttentionReason::Plan),
        CardAsk::SubSession { .. } | CardAsk::Unknown => None,
    }
}

/// `permission_settled`: the hooks beneath the plugin overruled `answer`.
pub fn settled_state(answer: CardAnswer, outcome: SettledOutcome, reason: &str) -> CardState {
    CardState::Settled {
        answer,
        outcome: match outcome {
            SettledOutcome::Denied => Overruled::Denied,
            SettledOutcome::Ask => Overruled::Ask,
        },
        reason: reason.to_owned(),
    }
}

/// The bridge's `answer` for a person's answer to `request`'s card; `None` when the answer does
/// not fit the card (another kind, an option or a label it does not have, a question left
/// unanswered). A sub-session's answer is the sub-session rules' to give.
pub fn bridge_answer(request: &PermissionRequest, answer: &CardAnswer) -> Option<BridgeCommand> {
    let command = |decision, answers, message, suggestion| BridgeCommand::Answer {
        id: request.id.clone(),
        decision,
        answers,
        message,
        suggestion,
        label: answer_label(answer),
    };
    match (request.kind, answer) {
        (_, CardAnswer::Terminal) => Some(command(Decision::Terminal, None, None, None)),
        (
            RequestKind::Permission,
            CardAnswer::Permission {
                decision,
                option,
                note,
            },
        ) => {
            let decision = match decision {
                PermissionDecision::Allow => Decision::Allow,
                PermissionDecision::AllowSession => Decision::AllowSession,
                PermissionDecision::Deny => Decision::Deny,
                PermissionDecision::Unknown => return None,
            };
            let suggestion = match option {
                Some(index) if decision == Decision::Allow => {
                    let options = offered_options(&request.suggestions);
                    options.iter().find(|offered| offered.index == *index)?;
                    Some(u32::from(*index))
                }
                Some(_) => return None,
                None => None,
            };
            Some(command(decision, None, note.clone(), suggestion))
        }
        (
            RequestKind::Question,
            CardAnswer::Question {
                is_skipped: true,
                answers,
            },
        ) => answers
            .is_empty()
            .then(|| command(Decision::Deny, None, None, None)),
        (RequestKind::Question, CardAnswer::Question { answers, .. }) => {
            let questions = questions_of(request.input.as_ref());
            if answers.len() != questions.len() || questions.is_empty() {
                return None;
            }
            let mut by_text = Map::new();
            for ((question, text), given) in questions.iter().zip(answers) {
                by_text.insert(text.clone(), Value::String(answer_text(question, given)?));
            }
            Some(command(Decision::Allow, Some(by_text), None, None))
        }
        (RequestKind::Plan, CardAnswer::Plan { decision }) => match decision {
            PlanDecision::Approve { then } if PLAN_FOLLOW_MODES.contains(then) => {
                Some(command(Decision::Allow, None, None, None))
            }
            PlanDecision::KeepPlanning { note } => {
                Some(command(Decision::Deny, None, Some(note.clone()), None))
            }
            _ => None,
        },
        _ => None,
    }
}

/// One question's answer as the CLI takes it: several picks joined by `, `.
fn answer_text(question: &Question, given: &QuestionAnswer) -> Option<String> {
    let is_offered = |label: &String| question.options.iter().any(|option| &option.label == label);
    if !given.labels.iter().all(is_offered) || (!question.is_multi && given.labels.len() > 1) {
        return None;
    }
    let other = given
        .other
        .as_deref()
        .map(str::trim)
        .filter(|other| !other.is_empty());
    let text = if question.is_multi {
        let mut picks: Vec<&str> = given.labels.iter().map(String::as_str).collect();
        picks.extend(other);
        picks.join(", ")
    } else {
        other
            .or(given.labels.first().map(String::as_str))?
            .to_owned()
    };
    (!text.is_empty()).then_some(text)
}
