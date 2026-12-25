//! What the runner itself takes from the relay's lines before the engine gets each: whether the
//! relay is ready, the answers to the service's questions, that the server opened the
//! conversation, since when it keeps it, and what it is called. Every line still goes to the
//! engine, numbered as the log numbers it.

use std::time::Duration;

use cm_chat::codex::{CodexFact, CodexInput};
use cm_conversations::{MAX_TITLE, one_line, prompt_title};
use serde_json::Value;
use tokio::time::Instant;

use super::ask::named_by;
use super::runner::CodexRunner;
use crate::chat::recovery::Breakage;
use crate::chat::runner::folder_name;
use crate::codex::first_words;

/// JSON-RPC's "method not found": what the engine answers to requests it does not know.
const UNSUPPORTED: i64 = -32601;
/// What an official method's name looks like; nothing else of a request goes into the log.
const MAX_METHOD: usize = 80;
/// How often the server is asked for a conversation whose first turn may be about to begin.
const ASK_AGAIN: Duration = Duration::from_secs(1);

/// What the conversation is called, as far as it was heard.
#[derive(Debug, Default)]
pub(super) struct Title {
    /// The name the server keeps for it, which the person or Codex gave.
    name: Option<String>,
    pub(super) first_words: Option<String>,
}

impl Title {
    /// In the list's order (`docs/conversation-sync.md`), as for a conversation with Claude; a
    /// name the person gave in the app is the list's own, above all of these.
    fn of(&self, cwd: &str) -> String {
        let name = self.name.as_deref().map(|name| one_line(name, MAX_TITLE));
        let of_words = || prompt_title(first_words(self.first_words.as_deref()?)).title;
        name.filter(|name| !name.is_empty())
            .or_else(of_words)
            .unwrap_or_else(|| folder_name(cwd))
    }
}

pub(super) fn text<'a>(value: &'a Value, field: &str) -> Option<&'a str> {
    value
        .get(field)?
        .as_str()
        .filter(|text| !text.trim().is_empty())
}

/// Whether the relay failed at the worktree the conversation was to begin in.
fn is_of_worktree(failed: &Value) -> bool {
    text(failed, "reason") == Some("worktree")
}

/// Whether `method` asks the server to open a conversation.
fn is_open_request(method: &str) -> bool {
    matches!(method, "thread/start" | "thread/resume" | "thread/fork")
}

fn is_method(name: &str) -> bool {
    let is_plain = |byte: u8| byte.is_ascii_alphanumeric() || matches!(byte, b'/' | b'_' | b'-');
    name.len() <= MAX_METHOD && name.bytes().all(is_plain)
}

impl CodexRunner {
    pub(super) async fn on_line(&mut self, number: u64, line: &[u8]) {
        let read = std::str::from_utf8(line)
            .ok()
            .and_then(|line| Some((line, serde_json::from_str::<Value>(line).ok()?)));
        let Some((line, value)) = read else {
            self.counters.unreadable_lines += 1;
            return;
        };
        if let Some(thread) = named_by(&value) {
            // Whoever asked for a copy takes it up at once, before the list has it.
            self.accounts.note_thread(self.host.instance, thread);
        }
        for next in self.asking.hear(line, &value) {
            self.relay.write(next);
        }
        if self.may_yet_begin(&value) {
            self.open_at = Some(Instant::now() + ASK_AGAIN);
            return;
        }
        match value.get("type").and_then(Value::as_str) {
            Some("ready") => {
                self.has_been_ready = true;
                self.note_server(&value);
            }
            Some("closed") => self.is_linked = false,
            Some("worktree_opened") => self.note_worktree(&value),
            // The server is not there: a rebuild tries again a little later. Not for a worktree,
            // of which the person is told why it cannot be opened.
            Some("failed") if self.config.rebuild.is_some() && !is_of_worktree(&value) => {
                if self.break_off(Breakage::StartFailed) {
                    return;
                }
            }
            Some(_) => {}
            None => self.note(&value),
        }
        self.feed(CodexInput::Line {
            line: number,
            value,
        })
        .await;
        self.tell_closing().await;
    }

    /// Whoever listened first is the account's server, such as one that the person's own `codex`
    /// began: it may be of a version this app does not know.
    fn note_server(&mut self, ready: &Value) {
        let codex = self.accounts.status(self.host.instance);
        let ours = codex.and_then(|codex| codex.version);
        let is_strange = |version: &&str| ours.as_deref().is_some_and(|ours| ours != *version);
        self.strange_version = text(ready, "version").filter(is_strange).map(str::to_owned);
    }

    fn note(&mut self, value: &Value) {
        let Some(method) = value.get("method").and_then(Value::as_str) else {
            self.note_answer(value);
            return;
        };
        if value.get("id").is_some() {
            self.last_asked = is_method(method).then(|| method.to_owned());
            return;
        }
        let params = value.get("params").unwrap_or(&Value::Null);
        let is_own = !self.is_stand_in
            && text(params, "threadId")
                .is_some_and(|thread| thread.eq_ignore_ascii_case(&self.known_as.session));
        if !is_own {
            return;
        }
        if method == "thread/name/updated" {
            self.title.name = text(params, "threadName").map(str::to_owned);
            self.retitle();
        }
    }

    fn is_open_answer(&self, value: &Value) -> bool {
        let id = value.get("id").filter(|_| value.get("method").is_none());
        let asked = self.open_request.as_ref();
        id.is_some() && id == asked.and_then(|asked| asked.get("id"))
    }

    /// The server does not open a conversation that is let go, of which nobody heard a turn: the
    /// first may be about to begin there. It is asked again, for as long as there is time.
    fn may_yet_begin(&self, value: &Value) -> bool {
        let is_unheard = self.closing_until.is_some() && self.config.named.is_some();
        is_unheard && value.get("error").is_some() && self.is_open_answer(value)
    }

    /// The server opened the conversation, or said why not, which the engine reads.
    fn note_answer(&mut self, value: &Value) {
        if !self.is_open_answer(value) {
            return;
        }
        self.open_request = None;
        let Some(thread) = value.pointer("/result/thread") else {
            return;
        };
        self.is_linked = true;
        self.rebuilt();
        if let Some(token) = &self.config.mcp_token {
            // The next runner may find the server keeps it open as it is now.
            self.servers.opened(token, self.lacks_tools);
        }
        if let Some(name) = text(thread, "name") {
            self.title.name = Some(name.to_owned());
        }
        if self.title.first_words.is_none() {
            self.title.first_words = text(thread, "preview").map(str::to_owned);
        }
        if self.title.name.is_some() || self.title.first_words.is_some() {
            self.retitle();
        }
    }

    pub(super) fn retitle(&mut self) {
        let title = self.title.of(&self.host.cwd);
        if title != self.conversation.title() {
            self.pending
                .push_back(CodexInput::Fact(CodexFact::Title(title)));
        }
    }

    /// Writes one of the engine's lines to the relay.
    pub(super) fn send(&mut self, value: &Value) {
        let method = value.get("method").and_then(Value::as_str);
        if method.is_some_and(is_open_request) {
            self.open_request = Some(value.clone());
        }
        if value.pointer("/error/code").and_then(Value::as_i64) == Some(UNSUPPORTED) {
            tracing::info!(host = %self.host.id, method = ?self.last_asked, "Codex asked for something this app does not know; it was told so");
        }
        self.relay.write(format!("{value}\n"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn is_called_by_its_name_then_its_first_words_then_its_folder() {
        let mut title = Title::default();
        assert_eq!(title.of("/Users/me/app/"), "app");
        // As the server lists one that a picture alone began.
        title.first_words = Some("[Image]".into());
        assert_eq!(title.of("/Users/me/app"), "app");
        title.first_words = Some("Fix the login page".into());
        assert_eq!(title.of("/Users/me/app"), "Fix the login page");
        title.name = Some("\u{7}".into());
        assert_eq!(title.of("/Users/me/app"), "Fix the login page");
        title.name = Some(" Login\npage ".into());
        assert_eq!(title.of("/Users/me/app"), "Login page");
    }

    #[test]
    fn only_a_plain_method_name_is_ever_logged() {
        assert!(is_method("item/commandExecution/requestApproval"));
        for words in ["say hello", "a@example.com", "https://example.com/?a=b"] {
            assert!(!is_method(words), "{words}");
        }
        assert!(!is_method(&"x".repeat(MAX_METHOD + 1)));
    }
}
