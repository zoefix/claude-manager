//! Has the copies of an account's conversations follow what is said in them. Each time it was
//! read which there are (`threads`), those that changed since are read on from where their
//! copies end: over the account's line while that is open, one after the other, the last spoken
//! in first. Nothing starts for it, and nothing is opened in Codex.

use std::ops::ControlFlow;
use std::sync::Arc;
use std::time::{Duration, Instant};

use cm_chat::codex::past::Past;
use jiff::Timestamp;
use serde_json::Value;
use tokio::runtime::Handle;
use tokio_util::sync::CancellationToken;

use super::{Copies, Listed, ROOM};
use crate::codex::line::Line;
use crate::codex::link::{Link, Unanswered};
use crate::codex::needs::Needs;

/// What the copies of one account take together: those last spoken in go first.
const MAX_ACCOUNT_BYTES: u64 = 512 * 1024 * 1024;
/// After each, Codex has a rest for as long as that one took, and no longer than this.
const LONGEST_REST: Duration = Duration::from_secs(1);

/// Until the account is gone, or has no Codex any more.
pub(in crate::codex) async fn follow(line: Arc<Line>) {
    let mut needs = line.needs();
    loop {
        let listing = match needs.wait_for(Needs::has_to_copy).await {
            Ok(needs) => needs.listings,
            Err(_) => return,
        };
        go_through(&line, listing).await;
        line.change_needs(|needs| needs.copied_up_to(listing));
    }
}

/// Follows those that reading number `listing` found.
async fn go_through(line: &Arc<Line>, listing: u64) {
    let id = line.id;
    let Ok(store) = line.daemon().map(|daemon| daemon.store.clone()) else {
        return;
    };
    let rows = match store.call(move |store| store.codex_threads(id)).await {
        Ok(rows) => rows,
        Err(error) => {
            tracing::warn!(instance = %id, code = %error.code, "it could not be read which conversations with Codex to keep");
            return;
        }
    };
    let Some(link) = line.opened().await else {
        return;
    };
    let listed = rows.into_iter().map(|row| Listed {
        changed_at: line.changed_at(&row.thread),
        row,
    });
    let listed: Vec<Listed> = listed.collect();
    let waited_for = CancellationToken::new();
    let _ends_with_this = waited_for.clone().drop_guard();
    let needs = line.needs();
    let reader = Reader {
        copies: Arc::clone(line.copies()),
        link,
        runtime: Handle::current(),
        // Once they were listed anew, what was said last by then comes first.
        is_wanted: Box::new(move || {
            !waited_for.is_cancelled() && needs.borrow().listings == listing
        }),
    };
    if let Err(error) = tokio::task::spawn_blocking(move || reader.go_through(listed)).await {
        tracing::warn!(instance = %id, %error, "keeping conversations with Codex stopped");
    }
}

/// Goes through one listing, on a thread that may block.
struct Reader {
    copies: Arc<Copies>,
    link: Arc<Link>,
    runtime: Handle,
    is_wanted: Box<dyn Fn() -> bool + Send>,
}

impl Reader {
    /// Of `listed`, the last spoken in first.
    fn go_through(&self, mut listed: Vec<Listed>) {
        // Those that are in no list, or not the person's own, come after the others.
        listed.sort_by_key(|one| (one.row.is_archived, one.row.is_headless));
        let mut taken = 0;
        for one in &listed {
            let thread = &one.row.thread;
            if taken >= MAX_ACCOUNT_BYTES {
                self.copies.let_go(thread);
                continue;
            }
            let is_due = !one.row.is_archived && self.copies.is_due(one);
            if is_due && (!(self.is_wanted)() || self.copy(one).is_break()) {
                return;
            }
            taken += self.copies.bytes(thread);
        }
        let threads = listed.iter().map(|one| one.row.thread.as_str()).collect();
        self.copies.settle_unlisted(&threads, Timestamp::now());
    }

    /// Reads on in one of them. Breaks off where the line is closed: all are listed again once
    /// it opens.
    fn copy(&self, one: &Listed) -> ControlFlow<()> {
        let began = Instant::now();
        let mut past = Past::new(&one.row.thread);
        let mut ask = |method: &str, params: Value| {
            let answer = self.link.ask(method, params);
            self.runtime.block_on(answer)
        };
        let room = usize::try_from(ROOM).unwrap_or(usize::MAX);
        let read = self
            .copies
            .read_on(one, |is_known| past.since(is_known, room, &mut ask));
        match read {
            Ok(()) => {}
            Err(Unanswered::Gone) if self.link.is_over() => return ControlFlow::Break(()),
            // Codex says no, or nothing for too long.
            Err(Unanswered::Refused(_) | Unanswered::Gone) => self.copies.pass_over(one),
        }
        std::thread::sleep(began.elapsed().min(LONGEST_REST));
        ControlFlow::Continue(())
    }
}

#[cfg(test)]
#[path = "follow_tests.rs"]
mod tests;
