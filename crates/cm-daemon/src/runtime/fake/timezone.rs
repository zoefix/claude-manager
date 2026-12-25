//! A simulated Linux takes the account's time zone, unless a test says that it does not.

use cm_proto::{ApiError, ErrorCode};

use super::{FakeAccount, lock};

/// What a test said of an account's Linux.
#[derive(Default)]
pub(super) struct Refusals {
    left: u32,
    /// It refused the time zone it was given last.
    is_last: bool,
}

impl FakeAccount {
    /// Makes Linux fail the next `times` times that it is given a time zone, a start's included.
    pub(crate) fn refuse_timezone(&self, times: u32) {
        lock(&self.runtime.refusals)
            .entry(self.id)
            .or_default()
            .left = times;
    }

    /// As for a real account: at once while it is up, and otherwise as it starts.
    pub(crate) fn set_environment(&self) -> Result<(), ApiError> {
        if self.setup.borrow().is_none() || self.take_timezone() {
            return Ok(());
        }
        Err(
            ApiError::new(ErrorCode::GuestUnreachable, "Linux refused the time zone")
                .with_param("account", self.command()),
        )
    }

    /// Whether Linux took it.
    pub(super) fn take_timezone(&self) -> bool {
        let mut refusals = lock(&self.runtime.refusals);
        let Some(refusals) = refusals.get_mut(&self.id) else {
            return true;
        };
        refusals.is_last = refusals.left > 0;
        refusals.left = refusals.left.saturating_sub(1);
        !refusals.is_last
    }

    pub(crate) fn has_timezone(&self) -> bool {
        !lock(&self.runtime.refusals)
            .get(&self.id)
            .is_some_and(|refusals| refusals.is_last)
    }
}
