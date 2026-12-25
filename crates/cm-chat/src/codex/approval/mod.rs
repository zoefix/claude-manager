//! What the server asks before it goes on, as the card that asks the person, and their answer as
//! the server takes it.

mod command;
mod draft;
mod file_change;
mod folder;
mod line;
#[cfg(test)]
mod tests;
mod tool;

use cm_chat_proto::limits::one_line;
use cm_chat_proto::{CardAnswer, CardAsk, PermissionDecision};
use serde_json::{Value, json};

pub use self::folder::as_here as folder_as_here;
pub(crate) use self::line::{Line, on_the_card};
use super::asking::{self, Key};

/// What to do with a request of the server's.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Asked {
    /// The person decides.
    Card(Box<Approval>),
    /// Nobody is asked: `result` goes back at once, and the conversation says why by a notice.
    Settled { result: Value, notice: Option<Line> },
}

/// One request that waits for the person.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Approval {
    pub(crate) ask: CardAsk,
    /// What the desktop draws the card from (`DesktopCardInput`); null when `ask` says it all.
    pub(crate) input: Value,
    /// What is said on it, a list, this app's own words with their codes; null when nothing is.
    pub(crate) words: Value,
    /// "For this conversation" can be promised.
    pub(crate) can_remember: bool,
    kind: Kind,
}

/// The words the server takes the answer in.
#[derive(Debug, Clone, PartialEq)]
enum Kind {
    /// A command, or a change to files. `rule` is what "always" accepts, just as it was proposed.
    Decision {
        rule: Option<Value>,
    },
    /// A tool of an MCP server.
    Action,
    Questions(Vec<Key>),
}

/// What the person chose of what a card offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Choice {
    Once,
    Session,
    Always,
    Refuse,
}

/// What `method`, a request of the server's, asks; none for one this app does not know, which is
/// answered as unsupported. `item` is the official item it is about, where it was heard of;
/// `agent` names the subagent that asks, none for the conversation itself.
pub(crate) fn asked(
    method: &str,
    params: &Value,
    item: Option<&Value>,
    agent: Option<&str>,
) -> Option<Asked> {
    let card = |approval| Asked::Card(Box::new(approval));
    match method {
        "item/commandExecution/requestApproval" => {
            Some(card(command::approval(params, item, agent)))
        }
        "item/fileChange/requestApproval" => Some(card(file_change::approval(params, item, agent))),
        "mcpServer/elicitation/request" => Some(tool::asked(params, agent)),
        "item/tool/requestUserInput" => Some(questions(params, agent)),
        // To grant none of the permissions is how the server is told no.
        "item/permissions/requestApproval" => Some(Asked::Settled {
            result: json!({ "permissions": {}, "scope": "turn" }),
            notice: Some(no_more_permissions(agent)),
        }),
        _ => None,
    }
}

fn no_more_permissions(agent: Option<&str>) -> Line {
    let text = format!("{}另外要更多权限。这里还不能给，已经回绝。", who(agent));
    Line::new("codex_permissions_refused", text).by(agent)
}

fn questions(params: &Value, agent: Option<&str>) -> Asked {
    let mut found = asking::read(params);
    if found.questions.is_empty() {
        return Asked::Settled {
            result: asking::unanswered(&found.keys),
            notice: None,
        };
    }
    let mut lines = Vec::new();
    if agent.is_some()
        && let Some(first) = found.questions.first_mut()
    {
        let asks = Line::new("codex_card_asks", format!("{}问：", who(agent)));
        first.text = format!("{}{}", asks.text, first.text);
        lines.push(asks.by(agent));
    }
    Asked::Card(Box::new(Approval {
        ask: CardAsk::Question {
            questions: found.questions,
            is_in_passing: false,
        },
        input: Value::Null,
        words: line::told(&lines, &[]),
        can_remember: false,
        kind: Kind::Questions(found.keys),
    }))
}

/// Who asks, as the start of a sentence.
fn who(agent: Option<&str>) -> String {
    match agent.map(one_line) {
        None => "Codex ".to_owned(),
        Some(name) if name.is_empty() => "子代理".to_owned(),
        Some(name) => format!("子代理「{name}」"),
    }
}

impl Approval {
    /// The `result` that says `answer`; none for an answer that does not fit the card.
    pub(crate) fn answer(&self, answer: &CardAnswer) -> Option<Value> {
        match (answer, &self.ask, &self.kind) {
            (
                CardAnswer::Question {
                    answers,
                    is_skipped,
                },
                CardAsk::Question { questions, .. },
                Kind::Questions(keys),
            ) => asking::result(questions, keys, answers, *is_skipped),
            (
                CardAnswer::Permission {
                    decision, option, ..
                },
                CardAsk::Permission { .. },
                kind,
            ) => kind.result(self.choice(*decision, *option)?),
            _ => None,
        }
    }

    /// What of `answer` may stand on the card: a secret is for the server alone.
    pub(crate) fn kept(&self, answer: CardAnswer) -> CardAnswer {
        match (&self.ask, answer) {
            (
                CardAsk::Question { questions, .. },
                CardAnswer::Question {
                    answers,
                    is_skipped,
                },
            ) => CardAnswer::Question {
                answers: asking::kept(questions, answers),
                is_skipped,
            },
            (_, answer) => answer,
        }
    }

    fn choice(&self, decision: PermissionDecision, option: Option<u8>) -> Option<Choice> {
        match (decision, option) {
            (PermissionDecision::Allow, None) => Some(Choice::Once),
            (PermissionDecision::Allow, Some(index)) => {
                self.offers(index).then_some(Choice::Always)
            }
            (PermissionDecision::AllowSession, None) => {
                self.can_remember.then_some(Choice::Session)
            }
            (PermissionDecision::Deny, None) => Some(Choice::Refuse),
            _ => None,
        }
    }

    fn offers(&self, index: u8) -> bool {
        matches!(&self.ask, CardAsk::Permission { options, .. }
            if options.iter().any(|option| option.index == index))
    }

    /// What to tell the model beside a refusal: the person's own reason, where the official
    /// answer has no place for it.
    pub(crate) fn reason_to_steer<'a>(&self, answer: &'a CardAnswer) -> Option<&'a str> {
        match (answer, &self.kind) {
            (
                CardAnswer::Permission {
                    decision: PermissionDecision::Deny,
                    note,
                    ..
                },
                Kind::Decision { .. } | Kind::Action,
            ) => note
                .as_deref()
                .map(str::trim)
                .filter(|note| !note.is_empty()),
            _ => None,
        }
    }
}

impl Kind {
    fn result(&self, choice: Choice) -> Option<Value> {
        match self {
            Kind::Decision { rule } => {
                let decision = match choice {
                    Choice::Once => json!("accept"),
                    Choice::Session => json!("acceptForSession"),
                    Choice::Always => {
                        let rule = rule.as_ref()?;
                        json!({ "acceptWithExecpolicyAmendment": { "execpolicy_amendment": rule } })
                    }
                    Choice::Refuse => json!("decline"),
                };
                Some(json!({ "decision": decision }))
            }
            Kind::Action => Some(match choice {
                Choice::Once => json!({ "action": "accept", "content": {} }),
                Choice::Session => accepted_for("session"),
                Choice::Always => accepted_for("always"),
                Choice::Refuse => json!({ "action": "decline" }),
            }),
            Kind::Questions(_) => None,
        }
    }
}

fn accepted_for(persist: &str) -> Value {
    json!({ "action": "accept", "content": {}, "_meta": { "persist": persist } })
}
