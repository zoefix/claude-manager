//! What the recording's client asked of the server that a person asks for with a command.

use serde_json::Value;

use super::player::{Player, assert_done};
use super::sample::Line;

impl Player<'_> {
    /// The client's request at `at`, typed by a person as the command it is.
    pub(super) fn order(&mut self, at: usize) {
        let line = &self.sample.lines[at];
        self.clear_queue();
        self.acting = Some(at);
        let key = format!("said-{}", line.number);
        let outcome = self.harness.send_as(&key, &command_of(line), Vec::new());
        self.serve();
        let is_sent = self.acting.take().is_none();
        if self.is_shaken {
            if !is_sent {
                self.take_out(&key);
            }
            return;
        }
        assert_done(line, &outcome);
        assert!(is_sent, "line {} was not sent", line.number);
    }

    /// The engine asks for it, and gets the recording's answer when that comes.
    pub(super) fn take_order(&mut self, id: &Value, asked: &Value) {
        let sample = self.sample;
        let at = self.acting.take();
        let at = at.unwrap_or_else(|| panic!("nobody asked for it: {asked}"));
        let line = &sample.lines[at];
        assert_eq!(asked["method"].as_str(), line.method());
        let target = |params: &Value| params["target"].clone();
        let (meant, sent) = (target(line.params()), target(&asked["params"]));
        assert_eq!(sent["type"], meant["type"], "line {}", line.number);
        let answer = sample.other_half(at).expect("an answer");
        self.awaited.insert(answer, id.clone());
    }
}

fn command_of(line: &Line) -> String {
    let target = &line.params()["target"];
    let word = |name: &str| target[name].as_str().unwrap_or_default();
    let command = match target["type"].as_str() {
        None => return "/compact".to_owned(),
        Some("baseBranch") => format!("/review branch {}", word("branch")),
        Some("commit") => format!("/review commit {} {}", word("sha"), word("title")),
        Some("custom") => format!("/review {}", word("instructions")),
        Some(_) => "/review".to_owned(),
    };
    command.trim_end().to_owned()
}
