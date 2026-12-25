//! OpenAI's own program in a simulated account's Linux, as a test brings things about there.

mod turns;

use std::path::Path;
use std::sync::Arc;

use cm_model::InstanceId;
use cm_proto::InstanceTarget;
use serde_json::Value;

pub use self::turns::{CodexQuestion, CodexTurn, open_codex_crew_tools};
use super::{daemon, simulated};
use crate::codex::{CodexAccounts, official};
use crate::runtime::FakeAccount;
pub use crate::runtime::{CodexPerson, CodexTroubles};

/// The Codex of one simulated account.
pub struct GuestCodex(Arc<FakeAccount>);

/// Somebody else connected to its service, until dropped: a `codex` in a terminal.
pub struct TerminalCodex {
    _relay: crate::mcp::GuestPipe,
}

pub fn guest_codex(data: &Path, instance: InstanceId) -> Option<GuestCodex> {
    Some(GuestCodex(simulated(data, instance)?))
}

impl GuestCodex {
    /// The daemon ended and started again, which leaves the disk of the account's Linux as it was:
    /// `next` has what this one had.
    pub fn goes_on_as(&self, next: &Self) {
        next.0.take_codex_disk(&self.0);
    }

    /// From now on this does not work, and all else does.
    pub fn trouble(&self, troubles: CodexTroubles) {
        self.0.trouble_codex(troubles);
    }

    /// Somebody else is signed in from now on, which nothing tells: as after `codex login` in a
    /// terminal.
    pub fn set_person(&self, person: CodexPerson) {
        self.0.set_codex_person(person);
    }

    /// The account with this email signs in where a sign-in waits; `false` when none does.
    pub fn sign_in(&self, email: &str) -> bool {
        self.0.finish_codex_login(Ok(email.to_owned()))
    }

    /// The sign-in that waits fails with these words; `false` when none does.
    pub fn fail_sign_in(&self, words: &str) -> bool {
        self.0.finish_codex_login(Err(words.to_owned()))
    }

    /// It has the conversation `row` names (`id`) from now on, or it reads so, which nothing
    /// tells: as its list gives it, with what `row` leaves out as it was or made up. One with
    /// `isArchived` is archived, and with one that `isBusyElsewhere` a program of its own goes on
    /// in a terminal, as `codex exec` does.
    pub fn put_thread(&self, row: Value) {
        self.0.put_codex_thread(row);
    }

    /// The conversation `id` as it has it now, with `isArchived`; `None` where it has none.
    pub fn thread(&self, id: &str) -> Option<Value> {
        self.0.codex_thread(id)
    }

    /// These are all the turns that the conversation `id` has had, oldest first: what the person
    /// said, and what Codex answered.
    pub fn put_turns(&self, id: &str, turns: &[(&str, &str)]) {
        let turns = turns.iter().zip(0..).map(|((asked, answer), number)| {
            let answer = official::answered(&format!("answer-{number}"), answer);
            official::turn(number, asked, &[answer])
        });
        self.0.put_codex_turns(id, turns.collect());
    }

    /// Its record of the conversation `id` has this picture, `index` of the message `reference` or
    /// the one that went by that name when it was sent.
    pub fn put_picture(&self, id: &str, reference: &str, index: u32, bytes: &[u8]) {
        self.0.put_codex_picture(id, reference, index, bytes);
    }

    /// It has this one no more, which nothing tells: as after `codex delete` in a terminal.
    pub fn lose_thread(&self, id: &str) {
        self.0.lose_codex_thread(id);
    }

    /// How much of the five hours OpenAI says is used, in percent.
    pub fn set_used(&self, percent: u8) {
        self.0.set_codex_used(percent);
    }

    /// The service tells everybody connected to it.
    pub fn tell(&self, method: &str, params: Value) {
        self.0.tell_codex(method, params);
    }

    /// Somebody starts `codex` in a terminal, which joins its service.
    pub async fn join(&self) -> TerminalCodex {
        self.0.codex_ready().await.expect("its Codex is there");
        TerminalCodex {
            _relay: self.0.codex_relay().expect("its Linux runs"),
        }
    }

    /// The service ends by itself.
    pub fn crash(&self) {
        self.0.crash_codex();
    }

    /// Whether its service runs.
    pub fn is_up(&self) -> bool {
        self.0.is_codex_up()
    }

    /// What its service was asked since this was last called.
    pub fn take_asked(&self) -> Vec<(String, Value)> {
        self.0.take_codex_asked()
    }
}

/// A phone reads `instance`'s list; `None` when it cannot.
pub async fn read_list_on_a_phone(data: &Path, instance: InstanceId) -> Option<()> {
    let target = InstanceTarget {
        instance: instance.to_string(),
    };
    let read = crate::conversations::index_for_lists(&*daemon(data)?, target).await;
    read.is_ok().then_some(())
}

/// The person has `thread` back that was taken off `instance`'s list, as the conversation starts
/// that they go on with; `false` where that is refused.
pub async fn bring_codex_thread_back(
    data: &Path,
    instance: InstanceId,
    thread: &str,
) -> Option<bool> {
    let accounts = Arc::clone(&daemon(data)?.codex);
    Some(accounts.bring_back(instance, thread).await.is_ok())
}

/// A conversation with `instance`'s Codex was refused for its sign-in.
pub fn doubt_codex_sign_in(data: &Path, instance: InstanceId) -> Option<()> {
    daemon(data)?.codex.doubt_sign_in(instance);
    Some(())
}
