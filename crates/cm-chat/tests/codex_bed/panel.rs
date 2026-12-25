//! The buttons of the desktop's panel, and what it shows of what became of them.

use cm_chat::codex::CodexInput;
use cm_chat::conversation::ViewerDesktopCommand;
use cm_chat_proto::desktop::{ChatDesktopCommand, DesktopOutcomeResult};
use cm_chat_proto::{Capability, ViewerRef, parse_request};
use serde_json::{Value, json};

use super::Bed;

impl Bed {
    /// Presses a button of the panel: the key its outcome is kept with.
    pub fn press(&mut self, action: Value) -> String {
        self.keys += 1;
        let key = format!("press-{}", self.keys);
        let chat = self.conversation.chat().clone();
        let command = json!({ "chat": chat, "key": key, "action": action });
        let command: ChatDesktopCommand =
            parse_request(&command.to_string()).expect("a sound desktop command");
        let mut capabilities = Capability::V1.to_vec();
        capabilities.extend_from_slice(Capability::DESKTOP);
        self.input(CodexInput::Desktop(ViewerDesktopCommand {
            viewer: ViewerRef {
                id: "desktop".to_owned(),
                name: None,
            },
            capabilities,
            command,
        }));
        let outcome = self.replies.pop().expect("a reply");
        assert!(outcome.is_ok(), "{outcome:?}");
        key
    }

    /// What became of the button pressed with `key`, and why; none while that is not known.
    pub fn outcome(&self, key: &str) -> Option<(DesktopOutcomeResult, String)> {
        let outcomes = self.conversation.chat_desktop().outcomes;
        let mut of_it = outcomes.into_iter().filter(|outcome| outcome.key == key);
        let outcome = of_it.next()?;
        assert_eq!(of_it.next(), None, "one word on each");
        Some((outcome.result, outcome.reason.unwrap_or_default()))
    }
}
