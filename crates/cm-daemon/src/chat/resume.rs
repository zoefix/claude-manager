//! [繼續] (stage2.md, daemon 重新啟動): a tab that takes a session up again starts in a new host,
//! and `chat.start` finds what the daemon kept of that session in the host it last ran in
//! (`conversation.json`): its id chain, how it started, its queue and whether its end was seen.
//! Only an ended host is looked at (only the daemon's runner keeps such a file), or the one whose
//! conversation just ended and gives way, its bridge still ending: the newest that kept the
//! session. Its queue, a switch of the model that waits, a turn cut off and the turn Codex ran
//! move to the new host once, images and all; the old host keeps none of them after. A rebuild
//! (`chat/supervisor.rs`) starts the same way from what its own host kept.

use std::sync::Arc;

use cm_proto::ChatHostState;
use cm_proto::chat::ResumeChat;

use super::persist::{self, SavedConversation};
use super::runner::config::{LaunchStart, RunnerConfig, SavedImage, SavedMessage};
use super::service::ChatService;
use crate::chat_host::{Host, files};

/// What another host kept of the session `resume` takes up.
pub(super) struct Kept {
    host: Arc<Host>,
    saved: SavedConversation,
}

impl ChatService {
    /// The newest host of `instance` but `target` that kept the session `resume` names: an ended
    /// one, or `left`, whose runner was let go for this start.
    pub(super) async fn kept_for(
        &self,
        instance: cm_model::InstanceId,
        target: &str,
        resume: &ResumeChat,
        left: Option<&str>,
    ) -> Option<Kept> {
        let accounts = |account| (self.surroundings.accounts)(account);
        let mut views = self.surroundings.hosts.list(Some(instance), accounts).await;
        // Whatever ran a host, what it kept tells whose conversation it was.
        views.retain(|view| {
            let is_over = matches!(view.state, ChatHostState::Ended { .. });
            view.id != target && (is_over || left == Some(view.id.as_str()))
        });
        let session = resume.session.to_ascii_lowercase();
        let mut found: Option<Kept> = None;
        for view in views {
            let Ok(host) = self.surroundings.hosts.get(&view.id, accounts).await else {
                continue;
            };
            let folder = host.folder.clone();
            let Ok(Some(saved)) = tokio::task::spawn_blocking(move || persist::load(&folder)).await
            else {
                continue;
            };
            let is_newer = found
                .as_ref()
                .is_none_or(|kept| kept.saved.updated_at < saved.updated_at);
            if takes_up(&saved, &session, resume.is_fork) && is_newer {
                found = Some(Kept { host, saved });
            }
        }
        found
    }

    /// The newest ended host of any account that kept `session` going on as itself.
    pub(super) async fn kept_anywhere(&self, session: &str) -> Option<Kept> {
        let accounts = |account| (self.surroundings.accounts)(account);
        let mut found: Option<Kept> = None;
        for view in self.surroundings.hosts.list(None, accounts).await {
            if !matches!(view.state, ChatHostState::Ended { .. }) {
                continue;
            }
            let Ok(host) = self.surroundings.hosts.get(&view.id, accounts).await else {
                continue;
            };
            let Some(kept) = Kept::of(host).await else {
                continue;
            };
            let is_newer = found
                .as_ref()
                .is_none_or(|found| found.saved.updated_at < kept.saved.updated_at);
            if takes_up(&kept.saved, session, false) && is_newer {
                found = Some(kept);
            }
        }
        found
    }
}

/// Whether `saved` goes on as `session`: the session it writes, or, for a fork never named,
/// the one it forked.
fn takes_up(saved: &SavedConversation, session: &str, is_fork: bool) -> bool {
    match (&saved.resume, &saved.start) {
        (Some(own), _) => !is_fork && own == session,
        (None, LaunchStart::Fork { session: origin }) => is_fork && origin == session,
        (None, _) => !is_fork && saved.chats.last().is_some_and(|last| last == session),
    }
}

impl Kept {
    /// What `host` kept of its conversation, whatever its state.
    pub(super) async fn of(host: Arc<Host>) -> Option<Self> {
        let folder = host.folder.clone();
        let saved = tokio::task::spawn_blocking(move || persist::load(&folder))
            .await
            .ok()
            .flatten()?;
        Some(Self { host, saved })
    }

    pub(super) fn host(&self) -> &Arc<Host> {
        &self.host
    }

    pub(super) fn saved(&self) -> &SavedConversation {
        &self.saved
    }

    /// How the conversation goes on in `target`: as it was kept, the queue's images moved
    /// there.
    pub(super) async fn config(&self, target: &Arc<Host>) -> Option<RunnerConfig> {
        let mut config = self.saved.resume_config()?;
        let mut queue = Vec::new();
        for mut message in std::mem::take(&mut config.queue) {
            message.images = self.move_images(target, &message).await;
            queue.push(message);
        }
        config.queue = queue;
        Some(config)
    }

    async fn move_images(&self, target: &Arc<Host>, message: &SavedMessage) -> Vec<SavedImage> {
        let mut moved = Vec::new();
        for image in &message.images {
            match copy(&self.host, target, image).await {
                Ok(stored) => moved.push(SavedImage {
                    image: image.image.clone(),
                    stored,
                }),
                Err(error) => {
                    tracing::warn!(host = %target.id, error = %error.message, "a waiting message lost an image");
                }
            }
        }
        moved
    }

    /// The old host keeps no queue, no switch and no running turn once another took them, nor that
    /// its last turn did not finish: what came of the conversation since is the other's to know.
    pub(super) async fn forget_queue(self) {
        let Self { host, mut saved } = self;
        if saved.queue.is_empty()
            && saved.switch.is_none()
            && saved.running_turn.is_none()
            && !saved.is_turn_unfinished
        {
            return;
        }
        saved.queue.clear();
        saved.limit = None;
        saved.running_turn = None;
        saved.switch = None;
        saved.is_turn_unfinished = false;
        let _saving = host.saving.lock().await;
        if host.lock().is_removed {
            return;
        }
        let folder = host.folder.clone();
        let written = tokio::task::spawn_blocking(move || persist::save(&folder, &saved)).await;
        if !matches!(written, Ok(Ok(()))) {
            tracing::warn!(host = %host.id, "could not let go of a queue another tab took");
        }
    }
}

/// What `host` itself kept of its conversation, for a rebuild in the same host: the same start
/// [繼續] makes from it, its queue's images already there.
pub(super) async fn kept_here(host: &Arc<Host>) -> Option<RunnerConfig> {
    let folder = host.folder.clone();
    let saved = tokio::task::spawn_blocking(move || persist::load(&folder))
        .await
        .ok()
        .flatten()?;
    saved.resume_config()
}

async fn copy(
    from: &Arc<Host>,
    to: &Arc<Host>,
    image: &SavedImage,
) -> Result<String, cm_proto::ApiError> {
    let missing = || cm_proto::ApiError::not_found("image", "?");
    let stored = from
        .lock()
        .images
        .iter()
        .find(|stored| stored.id == image.stored)
        .cloned()
        .ok_or_else(missing)?;
    let folder = from.folder.clone();
    let bytes = tokio::task::spawn_blocking(move || files::read(&folder, &stored))
        .await
        .map_err(|error| crate::errors::internal("could not read an image", &error))?
        .map_err(|error| crate::errors::internal("could not read an image", &error))?;
    let kind = crate::chat_host::ImageKind::sniff(&bytes).ok_or_else(missing)?;
    let _saving = to.saving.lock().await;
    {
        let state = to.lock();
        if state.is_removed {
            return Err(missing());
        }
        files::fits(&state.images, 0, bytes.len() as u64)?;
    }
    let folder = to.folder.clone();
    let written = tokio::task::spawn_blocking(move || files::write(&folder, &bytes, kind))
        .await
        .map_err(|error| crate::errors::internal("could not keep an image", &error))?
        .map_err(|error| crate::errors::internal("could not keep an image", &error))?;
    to.lock().images.push(written.clone());
    Ok(written.id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::runner::config::LaunchChoice;

    const ONE: &str = "0f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";
    const TWO: &str = "1f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";

    fn saved(start: LaunchStart) -> SavedConversation {
        SavedConversation::new(&RunnerConfig::new(start, LaunchChoice::default()))
    }

    #[test]
    fn takes_up_the_session_a_conversation_writes_or_the_fork_it_was() {
        let resumed = saved(LaunchStart::Resume {
            session: ONE.into(),
        });
        assert!(takes_up(&resumed, ONE, false));
        assert!(!takes_up(&resumed, ONE, true), "not as a fork");
        assert!(!takes_up(&resumed, TWO, false));
        let new = saved(LaunchStart::New {
            session: ONE.into(),
        });
        assert!(takes_up(&new, ONE, false));
        let fork = saved(LaunchStart::Fork {
            session: ONE.into(),
        });
        assert!(takes_up(&fork, ONE, true));
        assert!(
            !takes_up(&fork, ONE, false),
            "the original is not the fork's"
        );
        let mut named = fork.clone();
        named.resume = Some(TWO.into());
        named.chats = vec![TWO.into()];
        assert!(
            takes_up(&named, TWO, false),
            "a fork named goes on as itself"
        );
        assert!(!takes_up(&named, ONE, true));
    }
}
