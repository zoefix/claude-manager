//! What is kept of conversations by their sessions (what waits to go into one, `outbox.rs`, and
//! how it stands with its sub-sessions, `pairs.rs`) goes with them once they are deleted.

use std::collections::HashSet;
use std::path::PathBuf;

use super::{SubSessions, delivery, exchanges, family, outbox, pairs};

impl SubSessions {
    fn kept_folder(&self) -> Option<PathBuf> {
        delivery::folder_beside(&self.service()?.surroundings.hosts.root)
    }

    /// The conversations `sessions` were deleted: nothing waits for them any more, and those they
    /// were started from hold nothing for them either.
    pub(crate) fn deleted(&self, sessions: &HashSet<String>) {
        let (Some(service), Some(folder)) = (self.service(), self.kept_folder()) else {
            return;
        };
        let turn = self.keep_in_turn();
        let exchanged = folder.join(exchanges::KEPT_FOLDER);
        for session in sessions {
            outbox::save(&folder, session, &[]);
            pairs::save(&exchanged, session, &pairs::Pairs::new());
        }
        let lives = service.lives();
        // After a `/clear` a sub-session still goes by the id it was started under.
        let going_on: HashSet<String> = lives
            .iter()
            .map(|live| live.runner.status().borrow().clone())
            .filter(|status| status.ended.is_none())
            .map(|status| family::sub_session_id(&status))
            .collect();
        let is_gone = |id: &str| sessions.contains(id) && !going_on.contains(id);
        for live in &lives {
            exchanges::part(self, &turn, live, &is_gone);
        }
        pairs::part(&exchanged, &is_gone);
    }

    /// Every conversation was.
    pub(crate) fn all_deleted(&self) {
        let Some(folder) = self.kept_folder() else {
            return;
        };
        let _turn = self.keep_in_turn();
        match std::fs::remove_dir_all(&folder) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => {
                tracing::warn!(%error, "could not remove what was kept for sub-sessions");
            }
        }
    }
}
