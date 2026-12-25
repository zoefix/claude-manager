//! Receiver plugins in an account's Linux, for a team-managed seat
//! (`docs/receiver-plugins.md`). A package refused here or by Linux comes back as
//! `invalid_request`, which fails that plugin alone; anything else means Linux did not answer.

use cm_guest::GuestError;
use cm_instance::{
    InstallOutcome, InstalledPlugin, InstanceError, PluginPackage, PluginState, RemoveOutcome,
};
use cm_proto::ApiError;
use uuid::Uuid;

use super::{RealAccount, mapping};

/// How the helper in Linux says it refused a package or an operation.
const REFUSED: &str = "refused:";

impl RealAccount {
    pub(crate) async fn receiver_plugins(&self) -> Result<Vec<InstalledPlugin>, ApiError> {
        self.runtime
            .receiver_plugins()
            .await
            .map_err(|error| self.plugin_error(error))
    }

    /// After a time-out the helper may still have finished, as its record then says.
    pub(crate) async fn install_receiver_plugin(
        &self,
        plugin: &PluginPackage,
    ) -> Result<InstallOutcome, ApiError> {
        let error = match self.runtime.install_receiver_plugin(plugin).await {
            Ok(outcome) => return Ok(outcome),
            Err(error) => error,
        };
        if is_timeout(&error)
            && let Ok(records) = self.runtime.receiver_plugins().await
            && let Some(record) = records
                .into_iter()
                .find(|record| record.id == plugin.id && record.sha256 == plugin.sha256)
        {
            return Ok(match record.state {
                PluginState::Installed => InstallOutcome::Installed,
                PluginState::Failed => InstallOutcome::Failed {
                    exit_code: record.exit_code,
                    output: record.output,
                },
            });
        }
        Err(self.plugin_error(error))
    }

    pub(crate) async fn remove_receiver_plugin(&self, id: Uuid) -> Result<RemoveOutcome, ApiError> {
        let error = match self.runtime.remove_receiver_plugin(id).await {
            Ok(outcome) => return Ok(outcome),
            Err(error) => error,
        };
        if is_timeout(&error)
            && let Ok(records) = self.runtime.receiver_plugins().await
            && records.iter().all(|record| record.id != id)
        {
            return Ok(RemoveOutcome::Removed);
        }
        Err(self.plugin_error(error))
    }

    fn plugin_error(&self, error: InstanceError) -> ApiError {
        let is_refused = match &error {
            InstanceError::InvalidPlugin(_) => true,
            InstanceError::GuestCommand { detail, .. } => detail.trim_start().starts_with(REFUSED),
            _ => false,
        };
        if is_refused {
            ApiError::invalid_request(crate::errors::Chain(&error).to_string())
        } else {
            mapping::instance_error(error, &self.command())
        }
    }
}

fn is_timeout(error: &InstanceError) -> bool {
    matches!(error, InstanceError::Guest(GuestError::Timeout { .. }))
}
