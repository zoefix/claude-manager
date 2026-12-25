//! The account gets Claude, or loses it, while this daemon runs.

use std::sync::PoisonError;

use cm_proto::ApiError;

use super::{RealAccount, mapping};

impl RealAccount {
    pub(crate) fn want_claude(&self) {
        self.runtime.want_claude();
        self.mcp.set_has_claude(true);
    }

    pub(crate) async fn remove_claude(&self, deletes_records: bool) -> Result<(), ApiError> {
        self.mcp.set_has_claude(false);
        // Claude's own settings are not to be written while they go.
        self.mcp.until_registered().await;
        self.runtime
            .remove_claude(deletes_records)
            .await
            .map_err(|error| mapping::instance_error(error, &self.command()))?;
        self.remember_signed_in(None);
        *self.engines.lock().unwrap_or_else(PoisonError::into_inner) = None;
        Ok(())
    }
}
