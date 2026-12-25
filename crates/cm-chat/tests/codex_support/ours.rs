//! The messages the engine sends, which stand in the recording as the client's own.

use cm_chat::conversation::CommandOutcome;
use serde_json::{Value, json};

use super::image;
use super::player::{Player, assert_done};

/// A message of ours.
#[derive(Debug, Clone)]
pub(super) struct Said {
    pub key: String,
    /// The client's line it stands for, and the turn it went into.
    pub at: usize,
    pub turn: String,
    /// As the engine sent it, once it did.
    pub input: Option<Value>,
    /// The server's item of it.
    pub item: Option<String>,
}

impl Player<'_> {
    /// The client's message at `at`, sent by a person.
    pub(super) fn say(&mut self, at: usize) {
        let sample = self.sample;
        let line = &sample.lines[at];
        if line.method() == Some("turn/start") {
            self.clear_queue();
        }
        let answer = sample.other_half(at).expect("an answer");
        let answer = &sample.lines[answer].message["result"];
        let turn = answer["turn"]["id"]
            .as_str()
            .or_else(|| answer["turnId"].as_str());
        let key = format!("said-{}", line.number);
        self.said.push(Said {
            key: key.clone(),
            at,
            turn: turn.unwrap_or_default().to_owned(),
            input: None,
            item: None,
        });
        let (text, count) = message_in(&line.params()["input"]);
        let images = (1..=count).map(|n| image(&format!("img-{}-{n}", line.number)));
        let images = images.collect();
        let outcome = if line.method() == Some("turn/steer") {
            self.harness.next_step(&key, &text, images)
        } else {
            self.harness.send_as(&key, &text, images)
        };
        self.serve();
        let is_sent = self.said.last().is_some_and(|said| said.input.is_some());
        if self.is_shaken {
            if !is_sent {
                self.take_back(&key);
            }
            return;
        }
        if line.method() == Some("turn/start") {
            assert_done(line, &outcome);
        }
        assert!(is_sent, "line {} was not sent: {outcome:?}", line.number);
    }

    /// What the server lost, or a hook refused, waits for the person and would go along with
    /// what they send next. The client sent only that.
    pub(super) fn clear_queue(&mut self) {
        let waiting = self.harness.viewer().queue.iter();
        let waiting: Vec<String> = waiting.map(|entry| entry.id.clone()).collect();
        for entry in waiting {
            let outcome = self.unqueue(&entry);
            let is_gone = self.is_shaken || outcome.is_ok();
            assert!(is_gone, "{entry} stays: {outcome:?}");
        }
    }

    fn unqueue(&mut self, entry: &str) -> CommandOutcome {
        let taken = json!({ "kind": "unqueue", "entry": entry });
        self.harness.command(taken)
    }

    /// The engine thinks that a turn still runs, or is not open: the server has the message from
    /// someone else. One that is on its way already goes all the same.
    fn take_back(&mut self, key: &str) {
        self.said.pop();
        self.take_out(key);
    }

    /// What was sent under `key` waits: it does so no longer.
    pub(super) fn take_out(&mut self, key: &str) {
        let queue = &self.harness.viewer().queue;
        let entry = queue.iter().find(|entry| entry.key == key);
        if let Some(entry) = entry.map(|entry| entry.id.clone()) {
            assert!(self.unqueue(&entry).is_ok(), "{key} stays");
        }
    }

    /// Which message of ours the server's item at `at` is: it has the key the client gave. Where
    /// the client gave none, they stand in a turn in the order they went into it.
    pub(super) fn find_ours(&mut self, at: usize) {
        let params = self.sample.lines[at].params();
        let item = &params["item"];
        let (Some(turn), Some(id)) = (params["turnId"].as_str(), item["id"].as_str()) else {
            return;
        };
        let is_known = self
            .said
            .iter()
            .any(|said| said.item.as_deref() == Some(id));
        if item["type"] != "userMessage" || is_known {
            return;
        }
        let sample = self.sample;
        let is_it = |said: &&mut Said| {
            let asked = sample.lines[said.at].params();
            let has_its_key = asked["clientUserMessageId"] == item["clientId"];
            said.item.is_none() && said.turn == turn && has_its_key
        };
        if let Some(said) = self.said.iter_mut().find(is_it) {
            said.item = Some(id.to_owned());
        }
    }

    /// `value` with the messages the engine sent as it sent them: the server gives back the key
    /// and the content it was given.
    pub fn as_ours(&self, value: &Value) -> Value {
        let mut value = value.clone();
        self.put_ours(&mut value);
        value
    }

    fn put_ours(&self, value: &mut Value) {
        match value {
            Value::Array(entries) => entries.iter_mut().for_each(|entry| self.put_ours(entry)),
            Value::Object(fields) => {
                let is_message = fields.get("type").is_some_and(|kind| kind == "userMessage");
                let id = fields.get("id").and_then(Value::as_str);
                match self.sent_as(id.filter(|_| is_message)) {
                    Some((key, input)) => {
                        fields.insert("clientId".to_owned(), json!(key));
                        fields.insert("content".to_owned(), input.clone());
                    }
                    None => fields.values_mut().for_each(|entry| self.put_ours(entry)),
                }
            }
            _ => {}
        }
    }

    /// The key and the content the server's item `id` was sent with, if the engine sent it.
    fn sent_as(&self, id: Option<&str>) -> Option<(&str, &Value)> {
        let id = id?;
        let mut said = self.said.iter();
        let said = said.find(|said| said.item.as_deref() == Some(id))?;
        Some((said.key.as_str(), said.input.as_ref()?))
    }
}

/// The words of an official message as a person types them, a skill as the command it is, and how
/// many images are in it.
pub(super) fn message_in(input: &Value) -> (String, usize) {
    let entries = input.as_array().map_or(&[][..], Vec::as_slice);
    let texts = entries.iter().filter_map(|entry| entry["text"].as_str());
    let texts = texts.collect::<Vec<_>>().join("\n");
    let skills = entries.iter().filter(|entry| entry["type"] == "skill");
    let skills = skills.filter_map(|skill| Some(format!("/{}", skill["name"].as_str()?)));
    let words = skills.chain((!texts.is_empty()).then_some(texts));
    let is_image = |entry: &&Value| entry["type"] != "text" && entry["type"] != "skill";
    let images = entries.iter().filter(is_image);
    (words.collect::<Vec<_>>().join(" "), images.count())
}

/// Whether a skill goes along with an official message.
pub(super) fn names_a_skill(input: &Value) -> bool {
    let mut entries = input.as_array().into_iter().flatten();
    entries.any(|entry| entry["type"] == "skill")
}
