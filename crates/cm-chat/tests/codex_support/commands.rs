//! What viewers ask of the conversation, as the daemon passes it on.

use cm_chat::codex::CodexInput;
use cm_chat::conversation::{CommandOutcome, ViewerCommand, ViewerDesktopCommand};
use cm_chat_proto::desktop::ChatDesktopCommand;
use cm_chat_proto::{Capability, ChatCommand, ChatImage, ViewerKind, ViewerRef, parse_request};
use serde_json::{Value, json};

use super::Harness;

fn viewer_of(kind: ViewerKind) -> ViewerRef {
    ViewerRef {
        id: format!("{kind:?}").to_lowercase(),
        name: (kind == ViewerKind::Phone).then(|| "Zoe's phone".to_owned()),
    }
}

fn capabilities_of(kind: ViewerKind) -> Vec<Capability> {
    let mut capabilities = Capability::V1.to_vec();
    if kind == ViewerKind::Desktop {
        capabilities.extend_from_slice(Capability::DESKTOP);
    }
    capabilities
}

fn send_of(text: &str, images: &[ChatImage], when: &str) -> Value {
    let images: Vec<&str> = images.iter().map(|image| image.id.as_str()).collect();
    json!({ "kind": "send", "text": text, "images": images, "when": when })
}

impl Harness {
    fn next_key(&mut self) -> String {
        self.keys += 1;
        format!("press-{}", self.keys)
    }

    fn chat_command(&self, key: &str, action: &Value) -> ChatCommand {
        let chat = self.conversation.chat();
        let command = json!({ "chat": chat, "key": key, "action": action });
        parse_request(&command.to_string()).expect("a sound command")
    }

    /// `action` as the desktop asks it.
    pub fn command(&mut self, action: Value) -> CommandOutcome {
        let key = self.next_key();
        self.command_from(ViewerKind::Desktop, &key, &action, Vec::new())
    }

    pub fn command_from(
        &mut self,
        kind: ViewerKind,
        key: &str,
        action: &Value,
        images: Vec<ChatImage>,
    ) -> CommandOutcome {
        let command = self.chat_command(key, action);
        self.input(CodexInput::Command(ViewerCommand {
            viewer: viewer_of(kind),
            kind,
            is_persons: true,
            capabilities: capabilities_of(kind),
            command,
            images,
            checked: None,
        }));
        self.replies.pop().expect("a reply")
    }

    pub fn send(&mut self, text: &str) -> CommandOutcome {
        let key = self.next_key();
        self.send_as(&key, text, Vec::new())
    }

    pub fn send_as(&mut self, key: &str, text: &str, images: Vec<ChatImage>) -> CommandOutcome {
        let action = send_of(text, &images, "queue");
        self.command_from(ViewerKind::Desktop, key, &action, images)
    }

    pub fn send_now(&mut self, text: &str) -> CommandOutcome {
        self.command(send_of(text, &[], "now"))
    }

    /// A message of another conversation's, for the turn that runs.
    pub fn next_step(&mut self, key: &str, text: &str, images: Vec<ChatImage>) -> CommandOutcome {
        let command = self.chat_command(key, &send_of(text, &images, "queue"));
        self.input(CodexInput::NextStep(ViewerCommand {
            viewer: viewer_of(ViewerKind::Desktop),
            kind: ViewerKind::Desktop,
            is_persons: false,
            capabilities: vec![Capability::Queue, Capability::Images],
            command,
            images,
            checked: None,
        }));
        self.replies.pop().expect("a reply")
    }

    pub fn stop(&mut self) -> CommandOutcome {
        self.command(json!({ "kind": "stop" }))
    }

    pub fn answer_card(&mut self, card: &str, answer: Value) -> CommandOutcome {
        self.command(json!({ "kind": "answer", "card": card, "answer": answer }))
    }

    pub fn set_mode(&mut self, mode: &str) -> CommandOutcome {
        let is_dangerous = mode == "bypass";
        self.command(json!({ "kind": "setMode", "mode": mode, "confirmDangerous": is_dangerous }))
    }

    pub fn set_model(&mut self, model: &str) -> CommandOutcome {
        self.command(json!({ "kind": "setModel", "model": model }))
    }

    pub fn set_effort(&mut self, level: &str) -> CommandOutcome {
        self.command(json!({ "kind": "setEffort", "level": level }))
    }

    /// What only a desktop window asks.
    pub fn desktop(&mut self, action: Value) -> CommandOutcome {
        let key = self.next_key();
        let chat = self.conversation.chat();
        let command = json!({ "chat": chat, "key": key, "action": action });
        let command: ChatDesktopCommand =
            parse_request(&command.to_string()).expect("a sound desktop command");
        self.input(CodexInput::Desktop(ViewerDesktopCommand {
            viewer: viewer_of(ViewerKind::Desktop),
            capabilities: capabilities_of(ViewerKind::Desktop),
            command,
        }));
        self.replies.pop().expect("a reply")
    }
}
