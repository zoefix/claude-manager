//! The monitoring hook in an account's Linux, for a team-managed seat.

use cm_instance::{FollowOutput, FollowPosition, MonitorHooksStatus};
use cm_proto::ApiError;
use tokio::sync::mpsc;

use super::{RealAccount, mapping};

impl RealAccount {
    pub(crate) async fn monitor_hooks_status(&self) -> Result<MonitorHooksStatus, ApiError> {
        self.runtime
            .monitor_hooks_status()
            .await
            .map_err(|error| mapping::instance_error(error, &self.command()))
    }

    pub(crate) async fn install_monitor_hooks(&self) -> Result<(), ApiError> {
        self.runtime
            .install_monitor_hooks()
            .await
            .map_err(|error| mapping::instance_error(error, &self.command()))
    }

    pub(crate) async fn remove_monitor_hooks(&self) -> Result<(), ApiError> {
        self.runtime
            .remove_monitor_hooks()
            .await
            .map_err(|error| mapping::instance_error(error, &self.command()))
    }

    pub(crate) async fn set_renewal_reminder(
        &self,
        reminder: Option<&serde_json::Value>,
    ) -> Result<(), ApiError> {
        self.runtime
            .set_renewal_reminder(reminder)
            .await
            .map_err(|error| mapping::instance_error(error, &self.command()))
    }

    pub(crate) async fn follow_monitor_events(
        &self,
        from: FollowPosition,
        sink: mpsc::Sender<FollowOutput>,
    ) -> Result<(), ApiError> {
        self.runtime
            .follow_monitor_events(from, sink)
            .await
            .map_err(|error| mapping::instance_error(error, &self.command()))
    }
}
