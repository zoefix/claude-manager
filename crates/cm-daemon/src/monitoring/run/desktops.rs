//! Accounts that are no seat's, because Claude Code in Linux is signed in to an address nobody
//! listed, but whose Claude Desktop is signed in to a listed seat. The owner's decision: only
//! Claude Desktop's conversations are reported, as that seat's. Nothing else is the company's:
//! no proxy, plugins, renewal, copy limits, plan or Linux events, and no session of Claude Code's
//! own. The hook is in Linux all the same, as it writes of every session; the lines of the others
//! are dropped here (`owners.rs`).

use cm_instance::ClaudeSignIn;
use cm_model::{InstanceId, Provider};
use cm_proto::{InstanceState, InstanceStatus};
use tokio::time::Instant;

use super::{Live, Monitor, status_names_nobody, wall_ms};
use crate::monitoring::list;
use crate::monitoring::owners::Owners;
use crate::monitoring::saved::DesktopSeat;
use crate::monitoring::sessions::Tracker;

impl Monitor {
    /// The account's Claude Desktop, where Claude Code there has a sign-in of its own to another
    /// account: `None` until Linux was read.
    fn desktop_account(&self, id: InstanceId) -> Option<Option<String>> {
        let handle = self.daemon.instances.get(id)?;
        if !handle.has(Provider::Claude) {
            return Some(None);
        }
        let signed_in = handle.account()?.last_signed_in()?;
        let own = list::normalize(&signed_in.email);
        Some(
            signed_in
                .desktop
                .as_deref()
                .map(list::normalize)
                .filter(|desktop| *desktop != own),
        )
    }

    /// Claude Desktop's account is read with Claude Code's, whose status may stay as it was.
    pub(super) fn desktops_changed(&mut self) {
        let changed: Vec<InstanceId> = self
            .accounts
            .iter()
            .filter(|(id, live)| self.desktop_account(**id) != live.desktop)
            .map(|(id, _)| *id)
            .collect();
        for id in changed {
            if let Some(handle) = self.daemon.instances.get(id) {
                let status = handle.status();
                self.evaluate(id, &status);
            }
        }
    }

    /// Whether the account is one of these now; after [`Monitor::evaluate`] decided whether it is
    /// a seat's itself.
    pub(super) fn evaluate_desktop(&mut self, id: InstanceId) {
        let found = self.desktop_account(id);
        if let Some(live) = self.accounts.get_mut(&id) {
            live.desktop.clone_from(&found);
        }
        let Some(mailboxes) = self.mailboxes.as_ref().filter(|_| self.is_signed_in) else {
            return;
        };
        let kept = self.saved.desktops.get(&id).map(|seat| seat.email.clone());
        let wanted = if self.saved.accounts.contains_key(&id) {
            None
        } else {
            found
                .unwrap_or_else(|| kept.clone())
                .and_then(|email| mailboxes.find(&email))
        };
        match (kept, wanted) {
            (None, Some(email)) => self.begin_desktop(id, email),
            (Some(kept), Some(email)) if kept != email => {
                // Its sessions say themselves whose they are.
                if let Some(seat) = self.saved.desktops.get_mut(&id) {
                    seat.email = email;
                    self.is_dirty = true;
                }
            }
            (Some(_), None) => self.stop_desktop(id),
            _ => {}
        }
    }

    fn begin_desktop(&mut self, id: InstanceId, email: String) {
        tracing::info!(instance = %id, "the account's Claude Desktop is signed in to a team-managed seat; reporting its conversations alone");
        self.saved.desktops.insert(
            id,
            DesktopSeat {
                email,
                has_hook: false,
                installed: None,
            },
        );
        if self.cleanup.remove(&id) {
            self.is_cleanup_dirty = true;
        }
        self.is_dirty = true;
    }

    /// Ends the sessions reported for Claude Desktop's seat and forgets it; its hook stays, for a
    /// seat of the account's own to go on with.
    pub(super) fn end_desktop(&mut self, id: InstanceId) -> Option<DesktopSeat> {
        if !self.saved.desktops.contains_key(&id) {
            return None;
        }
        let ended = self
            .accounts
            .get_mut(&id)
            .map(|live| live.tracker.end_all(wall_ms(), Instant::now()));
        for report in ended.into_iter().flatten() {
            self.report(id, report);
        }
        let grace = self.intervals.hook_grace;
        if let Some(live) = self.accounts.get_mut(&id) {
            live.tracker = Tracker::new(grace);
            live.owners = Owners::default();
        }
        self.is_dirty = true;
        self.saved.desktops.remove(&id)
    }

    fn stop_desktop(&mut self, id: InstanceId) {
        let Some(seat) = self.end_desktop(id) else {
            return;
        };
        tracing::info!(instance = %id, "the account's Claude Desktop is no longer on a reported seat");
        if let Some(live) = self.accounts.get_mut(&id) {
            live.guest = None;
            live.running_since = None;
        }
        let is_running = self.is_running(id);
        if seat.has_hook || is_running {
            self.cleanup.insert(id);
            self.is_cleanup_dirty = true;
            if is_running {
                self.start_cleaning(id);
            }
        }
    }

    /// Follows the hook while Linux runs. Linux itself is not reported; when it goes, the
    /// sessions end.
    pub(super) fn follow_desktop_linux(&mut self, id: InstanceId, status: &InstanceStatus) {
        let grace = self.intervals.hook_grace;
        let live = self.accounts.entry(id).or_insert_with(|| Live::new(grace));
        let is_failed = matches!(status.state, InstanceState::Failed { .. });
        match &status.state {
            InstanceState::Running => {
                live.running_since = Some(status.since);
                self.start_guest(id);
            }
            InstanceState::Failed { .. } | InstanceState::Stopped => {
                live.guest = None;
                live.running_since = None;
                for report in live.tracker.end_all(wall_ms(), Instant::now()) {
                    let report = if is_failed {
                        report.at(status.since)
                    } else {
                        report
                    };
                    self.report(id, report);
                }
            }
            InstanceState::Starting { .. }
            | InstanceState::Stopping
            | InstanceState::Moving { .. }
            | InstanceState::Deleting => {}
        }
    }

    /// What Linux's own check says of the sign-in: only that the status should be read again, or,
    /// once both say nobody is signed in, that Claude Desktop's account is gone too.
    pub(super) fn desktop_sign_in(&mut self, id: InstanceId, sign_in: &ClaudeSignIn) {
        match sign_in {
            ClaudeSignIn::SignedIn { email } => {
                let observed = self
                    .accounts
                    .get(&id)
                    .and_then(|live| live.signed_in.clone().flatten());
                if observed != Some(list::normalize(email)) {
                    self.refresh_signed_in(id);
                }
            }
            ClaudeSignIn::SignedOut if status_names_nobody(&self.daemon, id) => {
                self.stop_desktop(id);
            }
            ClaudeSignIn::SignedOut => self.refresh_signed_in(id),
            ClaudeSignIn::Unknown => {}
        }
    }
}
