//! A worker that rested or could not work can again: what was kept of it goes, and each goal
//! told of it hears so, without being woken for it (`docs/crew.md`〈失敗〉).

use super::{SignIn, Worker};
use crate::crew::Crew;

impl Crew {
    /// What held `sign_in`, `ended`, is over.
    pub(super) fn worker_back(&self, sign_in: &SignIn, ended: Worker) {
        self.forget_worker_state(sign_in);
        if ended.told.is_empty() {
            return;
        }
        let Some(crew) = self.arc() else { return };
        let sign_in = sign_in.clone();
        tokio::spawn(async move { crew.tell_back(&sign_in, ended.told).await });
    }
}
