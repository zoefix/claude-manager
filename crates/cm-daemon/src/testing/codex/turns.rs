//! The conversations that go on with a simulated account's Codex: a test waits for the turn that
//! some words began and says what is done in it, which whoever has the conversation is told as
//! OpenAI's own program tells it.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use cm_model::InstanceId;
use jiff::Timestamp;
use serde_json::{Value, json};

use super::GuestCodex;
use crate::mcp::codex::OwnRun;
use crate::runtime::FakeAccount;
use crate::testing::{LeadConnection, daemon};

/// Longer than anything a test waits for here takes, also on a busy computer.
const PATIENCE: Duration = Duration::from_secs(45);

/// A turn in one of its conversations: it runs until the test ends it, or whoever has the
/// conversation stops it.
pub struct CodexTurn {
    account: Arc<FakeAccount>,
    thread: String,
    id: String,
}

/// What a turn asked, for whoever has the conversation to answer.
pub struct CodexQuestion {
    account: Arc<FakeAccount>,
    number: usize,
}

impl GuestCodex {
    /// The turn that runs, in any of its conversations, on a message with `words`; waits for one.
    pub async fn turn(&self, words: &str) -> CodexTurn {
        let found = until(|| self.0.codex_turn_given(words)).await;
        let (thread, id) = found.unwrap_or_else(|| panic!("a turn begins on {words:?}"));
        CodexTurn {
            account: Arc::clone(&self.0),
            thread,
            id,
        }
    }

    /// Everything the conversation `thread` was given, oldest first.
    pub fn given(&self, thread: &str) -> Vec<String> {
        self.0.codex_given(thread)
    }

    /// How the conversation `thread` was opened last, and with what: `{how, params}`, `how` being
    /// `thread/start`, `thread/resume` or `thread/fork`.
    pub fn opened(&self, thread: &str) -> Value {
        self.0.codex_opened(thread)
    }
}

impl CodexTurn {
    /// The id of its conversation.
    pub fn thread(&self) -> &str {
        &self.thread
    }

    pub fn is_running(&self) -> bool {
        self.account.is_codex_turn_running(&self.id)
    }

    /// Waits until its conversation was given a message with `words`; that message.
    pub async fn hears(&self, words: &str) -> String {
        let given = || self.account.codex_given(&self.thread).into_iter();
        let heard = until(|| given().rfind(|given| given.contains(words))).await;
        heard.unwrap_or_else(|| panic!("it hears {words:?} beside {:?}", given().as_slice()))
    }

    pub fn says(&self, words: &str) {
        self.shows("agentMessage", words);
    }

    /// It comes to `plan`, which the person is to look at once the turn is over.
    pub fn plans(&self, plan: &str) {
        self.shows("plan", plan);
    }

    fn shows(&self, kind: &str, words: &str) {
        let (began, ended) = (json!({ "text": "" }), json!({ "text": words }));
        self.account.show_in_codex(&self.thread, kind, began, ended);
    }

    /// It may not run `command` unless somebody lets it.
    pub fn asks_to_run(&self, command: &str) -> CodexQuestion {
        let params = json!({
            "kind": "command", "itemId": "call-1", "environmentId": "local",
            "startedAtMs": Timestamp::now().as_millisecond(),
            "command": format!("/bin/bash -lc '{command}'"),
            "commandActions": [{ "type": "unknown", "command": command }],
            "availableDecisions": ["accept", "cancel"],
        });
        let method = "item/commandExecution/requestApproval";
        self.waits(method, params, "waitingOnApproval")
    }

    pub fn asks(&self, question: &str, options: &[&str]) -> CodexQuestion {
        let options = options.iter();
        let options = options.map(|label| json!({ "label": label, "description": "" }));
        let params = json!({
            "itemId": "call-1", "isBlocking": true, "autoResolutionMs": null,
            "questions": [{
                "id": "question", "header": "", "question": question, "isOther": true,
                "isSecret": false, "options": options.collect::<Vec<_>>(),
            }],
        });
        self.waits("item/tool/requestUserInput", params, "waitingOnUserInput")
    }

    fn waits(&self, method: &str, params: Value, flag: &str) -> CodexQuestion {
        let asked = self
            .account
            .ask_in_codex(&self.thread, method, params, flag);
        CodexQuestion {
            account: Arc::clone(&self.account),
            number: asked.expect("its turn runs"),
        }
    }

    /// It went through.
    pub fn ends(&self) {
        self.account.finish_codex_turn(&self.thread, None);
    }

    /// It ends in an error: `kind` is Codex's own word for it, `null` where it has none.
    pub fn fails(&self, kind: Value, words: &str) {
        let error = json!({
            "message": words, "codexErrorInfo": kind, "additionalDetails": null,
        });
        self.account.finish_codex_turn(&self.thread, Some(error));
    }

    /// The account's five hours are used up in it, until `resets_at`.
    pub fn uses_up(&self, resets_at: Timestamp) {
        let resets_at = resets_at.as_second();
        self.account.use_up_codex(&self.thread, resets_at);
    }

    /// Waits until it is over, the test having ended nothing: somebody stopped it.
    pub async fn is_stopped(&self) {
        let stopped = until(|| (!self.is_running()).then_some(())).await;
        stopped.expect("its turn is stopped");
    }
}

impl CodexQuestion {
    pub fn is_open(&self) -> bool {
        self.account.codex_answer_to(self.number).is_none()
    }

    /// Waits for what it is answered: `null` where its turn is stopped first.
    pub async fn answer(&self) -> Value {
        let answered = until(|| self.account.codex_answer_to(self.number)).await;
        answered.expect("it is answered")
    }
}

/// A connection to the crew's own tools of `instance`'s conversation `thread` with Codex, on the
/// daemon whose data folder is `data`: a lead's, or a member's. One is there for as long as the
/// conversation is open, over all the runs that it is in.
pub async fn open_codex_crew_tools(
    data: &Path,
    instance: InstanceId,
    thread: &str,
    is_lead: bool,
) -> Option<Result<LeadConnection, String>> {
    let daemon = daemon(data)?;
    let known = Arc::clone(daemon.mcp.conversations());
    let token = known.token(instance, thread, None);
    let run = OwnRun::new(known, instance, token);
    if run.now().is_none() {
        return Some(Err("the conversation is in no run".to_owned()));
    }
    let tools = crate::crew::OwnTools::new(Arc::clone(&daemon.crew), run, is_lead);
    Some(LeadConnection::open(|pipe, cancel| tools.serve(pipe, cancel)).await)
}

/// What `find` comes to find; `None` where it never does.
async fn until<T>(mut find: impl FnMut() -> Option<T>) -> Option<T> {
    let looking = async {
        loop {
            if let Some(found) = find() {
                return found;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    tokio::time::timeout(PATIENCE, looking).await.ok()
}
