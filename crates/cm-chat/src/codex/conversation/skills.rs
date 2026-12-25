//! The skills on offer: the server lists them for the conversation's folder as that opens, and
//! again whenever it says that something about them changed.

use cm_chat_proto::desktop::DesktopSlashCommand;
use serde_json::{Map, Value, json};

use super::CodexConversation;
use super::lines::Ask;
use crate::codex::slash::{COMMANDS, Skills};

impl CodexConversation {
    pub(super) fn find_skills(&mut self) {
        let params = Map::from_iter([("cwds".to_owned(), json!([self.folder.now()]))]);
        self.ask("skills/list", params, Ask::Skills);
    }

    pub(super) fn on_skills(&mut self, outcome: Result<&Value, &Value>) {
        // Those of before stay where the server does not say.
        let Ok(answer) = outcome else { return };
        let skills = Skills::read(answer);
        if skills != self.skills {
            self.skills = skills;
            self.desktop.revision += 1;
        }
    }

    /// What a message can begin with, for the menu: the app's own commands, which viewers have
    /// words for, then the skills.
    pub(super) fn commands(&self) -> Vec<DesktopSlashCommand> {
        let own = COMMANDS.iter().map(|name| DesktopSlashCommand {
            name: (*name).to_owned(),
            description: String::new(),
            is_skill: false,
        });
        own.chain(self.skills.commands()).collect()
    }
}
