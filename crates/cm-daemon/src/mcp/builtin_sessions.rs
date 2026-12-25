//! `cm` in a person's conversation with Codex: the tools that start sub-sessions, message them
//! and list them, which Claude's conversations have from the app's plugin. What the model gives is
//! checked here and put to the same rules (`crate::chat::sub_sessions`), which answer as soon as
//! they can: only a start the person did not ask for waits, for its card. Whose conversation it is
//! the connection's token says; Codex tells which of its calls this is, so that the card is drawn
//! from the call itself and finds its answer again in the history.

mod asked;
mod said;
#[cfg(all(test, feature = "fake", unix))]
mod tests;

use std::sync::{Arc, Weak};

use async_trait::async_trait;
use cm_chat::codex::{SESSIONS_SERVER, START_OUTCOME, START_SESSION, ToolCaller};
use cm_chat::translate::SubSessionOutcome;
use cm_chat::wire::Decision;
use cm_chat_proto::SubSessionRefusal;
use cm_proto::chat::desktop::AppRequestKind;
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use self::asked::Choice;
use self::said::{Heard, Reply};
use super::GuestPipe;
use super::builtin_rpc::{self, Progress, Settings, Tools};
use super::codex::OwnRun;
use crate::chat::{ChatService, Live};

/// The name both agents know it by: its tools are `mcp__cm__…`.
pub(super) const NAME: &str = SESSIONS_SERVER;
/// The permission rule that lets its tools through: a start has a card of its own.
pub(super) const ALLOW_RULE: &str = "mcp__cm";

const SEND_TO_SESSION: &str = "send_to_session";
const LIST_SESSIONS: &str = "list_sessions";

const SETTINGS: Settings = Settings {
    name: NAME,
    instructions: "Sub-sessions: separate conversations of this account that the person sees in \
        Claude Manager. Start one to split work off, or to hand it to another agent this account \
        has (Claude, Codex); message them, list them. Each reports back here.",
    // The task and its background may take twenty thousand characters each.
    max_line: 1024 * 1024,
    max_calls: 8,
    busy: "This call did not run: too many others of this conversation still wait. Call again \
           once one of them has its answer.",
};

const UNKNOWN_CALL: &str = "This call did not run: Codex did not say which call of the \
     conversation it is.";
const ONLY_MAIN: &str = "Only the main conversation can start or reach sub-sessions.";
const NOT_OPEN: &str = "This conversation is not open in Claude Manager now, so it reaches no \
     sub-sessions.";

/// Serves one connection until it ends or `cancel` fires.
pub(super) async fn serve(
    chats: Weak<ChatService>,
    run: OwnRun,
    pipe: GuestPipe,
    cancel: CancellationToken,
) {
    let mut tools = Sessions {
        chats,
        run,
        choice: None,
    };
    // Codex lists the tools once: they name an agent added later in the next conversation.
    tools.choice = tools.agents().await;
    builtin_rpc::serve(&SETTINGS, Arc::new(tools), pipe, cancel).await;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tool {
    Start,
    Send,
    List,
}

impl Tool {
    fn named(name: &str) -> Option<Self> {
        match name {
            START_SESSION => Some(Self::Start),
            SEND_TO_SESSION => Some(Self::Send),
            LIST_SESSIONS => Some(Self::List),
            _ => None,
        }
    }

    fn kind(self) -> AppRequestKind {
        match self {
            Self::Start => AppRequestKind::StartSession,
            Self::Send => AppRequestKind::SessionMessage,
            Self::List => AppRequestKind::Sessions,
        }
    }
}

/// What a call comes to.
struct Answer {
    reply: Reply,
    /// What came of a start, for its card (`SubSessionOutcome::label`).
    label: Option<String>,
}

impl Answer {
    fn refused(words: &str) -> Self {
        Self {
            reply: Err(words.to_owned()),
            label: None,
        }
    }

    /// The `result` of the call. The model reads its words alone.
    fn result(self) -> Value {
        let (words, is_error) = match self.reply {
            Ok(words) => (words, false),
            Err(words) => (words, true),
        };
        let mut result = json!({
            "content": [{ "type": "text", "text": words }],
            "isError": is_error,
        });
        if let Some(label) = self.label {
            result["_meta"] = json!({ START_OUTCOME: label });
        }
        result
    }
}

/// The tools of one conversation.
struct Sessions {
    chats: Weak<ChatService>,
    run: OwnRun,
    /// Whom the tools name, as they were listed; none where the account had Codex alone: then
    /// they say nothing of any agent.
    choice: Option<Choice>,
}

impl Sessions {
    /// The conversation as it is open now; none for one the crew has.
    fn conversation(&self) -> Option<(Arc<ChatService>, Arc<Live>)> {
        if self.run.now().is_some() {
            return None;
        }
        let (service, account) = (self.chats.upgrade()?, self.run.account());
        let mut sessions = self.run.sessions().into_iter();
        let live = sessions.find_map(|session| {
            let live = service.live_session(account, &session)?;
            (live.host.instance == account).then_some(live)
        })?;
        Some((service, live))
    }

    /// Whom its sub-sessions can be with now.
    async fn agents(&self) -> Option<Choice> {
        let (service, live) = self.conversation()?;
        let agents = service.sub_sessions.agents(&live).await?;
        Some(Choice {
            about: agents.about()?,
            words: agents.words(),
        })
    }

    async fn put(&self, tool: Tool, given: &Value, meta: &Value) -> Answer {
        // Without that its card could never be answered.
        let Some(caller) = ToolCaller::of(meta) else {
            return Answer::refused(UNKNOWN_CALL);
        };
        let Some((service, live)) = self.conversation() else {
            return Answer::refused(NOT_OPEN);
        };
        let own = live.chat().session;
        let is_own = |thread: &String| thread.eq_ignore_ascii_case(&own);
        if tool != Tool::List && !caller.thread.as_ref().is_none_or(is_own) {
            return Answer::refused(ONLY_MAIN);
        }
        let input = match tool {
            // By the agents there are now: the account may have another since the tools were
            // listed, and `list_sessions` names that one.
            Tool::Start => asked::start(given, self.agents().await.as_ref()),
            Tool::Send => asked::message(given),
            Tool::List => Ok(json!({})),
        };
        let input = match input {
            Ok(input) => input,
            Err(words) => {
                return Answer {
                    reply: Err(words),
                    label: (tool == Tool::Start).then(invalid).flatten(),
                };
            }
        };
        let title = asked::text(&input, "title").unwrap_or_default().to_owned();
        let rules = &service.sub_sessions;
        let answered = rules.call(&live, &caller.item, tool.kind(), Some(input));
        let Some(answered) = answered.await else {
            return Answer::refused(NOT_OPEN);
        };
        let heard = Heard {
            is_allowed: answered.decision == Decision::Allow,
            answers: &answered.answers,
            message: answered.message.as_deref(),
        };
        let reply = match tool {
            Tool::Start => said::start(&heard, &title),
            Tool::Send => said::message(&heard),
            Tool::List => said::list(&heard),
        };
        Answer {
            reply,
            label: answered.label,
        }
    }
}

/// Of a start that was not even put to the rules, for its card.
fn invalid() -> Option<String> {
    let outcome = SubSessionOutcome {
        is_started: false,
        session: None,
        refusal: Some(SubSessionRefusal::Invalid),
        limit: None,
        resets_at: None,
    };
    outcome.label()
}

#[async_trait]
impl Tools for Sessions {
    fn definitions(&self) -> Value {
        asked::definitions(self.choice.as_ref())
    }

    async fn call(&self, name: String, arguments: Value, progress: Progress) -> Value {
        self.call_with(name, arguments, Value::Null, progress).await
    }

    async fn call_with(
        &self,
        name: String,
        arguments: Value,
        meta: Value,
        _progress: Progress,
    ) -> Value {
        let answer = match Tool::named(&name) {
            Some(tool) => self.put(tool, &arguments, &meta).await,
            None => Answer::refused("there is no such tool"),
        };
        answer.result()
    }
}
