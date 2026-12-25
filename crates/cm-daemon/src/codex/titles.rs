//! The titles that the person gives conversations with Codex, which go by them in Codex as well.
//! The app keeps each at once, whether Linux runs or not, and Codex is told of it when it is next
//! read which conversations it has. Codex never gives up a name it has.

use cm_conversations::{MAX_TITLE, one_line};
use serde_json::json;

use super::line::Line;
use super::link::{Link, Unanswered};

impl Line {
    /// Tells Codex what the person calls those of its conversations that it calls otherwise.
    /// Whoever asks has the list for themselves ([`Line::list_alone`]).
    pub(super) async fn tell_titles(&self, link: &Link) {
        let id = self.id;
        let Ok(store) = self.daemon().map(|daemon| daemon.store.clone()) else {
            return;
        };
        let titles = store
            .call(move |store| store.codex_titles_to_tell(id))
            .await
            .unwrap_or_default();
        let mut has_told = false;
        for (thread, title) in titles {
            // As it reads once Codex lists it.
            let name = one_line(&title, MAX_TITLE);
            let asked = json!({ "threadId": thread, "name": name });
            match link.ask("thread/name/set", asked).await {
                Ok(_) => {}
                Err(Unanswered::Refused(_)) => {
                    // It may be archived or gone since. It is told next time.
                    tracing::debug!(instance = %id, "an account's Codex did not take a title");
                    continue;
                }
                Err(Unanswered::Gone) => break,
            }
            let saved = store
                .call(move |store| store.codex_thread_titled(id, &thread, &title, &name))
                .await;
            has_told |= saved.is_ok();
        }
        if has_told && let Ok(daemon) = self.daemon() {
            crate::conversations::index_changed(&daemon, id);
        }
    }
}
