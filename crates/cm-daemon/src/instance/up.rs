//! Bringing an account's Linux up for work in it.

use cm_model::Instance;
use cm_proto::{ApiError, ErrorCode, InstanceState};

use super::{ActivityGuard, InstanceHandle};
use crate::auth::Auth;

/// Has Linux up, which does not stop for being idle for as long as what comes back is there. Not
/// for an account that may not start.
pub(crate) async fn up(
    instance: &Instance,
    handle: &InstanceHandle,
    auth: &Auth,
) -> Result<ActivityGuard, ApiError> {
    start(instance, handle, auth).await?;
    handle.hold().await
}

/// Starts Linux once, as opening a session does: when somebody stops it meanwhile, that holds.
async fn start(instance: &Instance, handle: &InstanceHandle, auth: &Auth) -> Result<(), ApiError> {
    if handle.with_status(|status| status.state == InstanceState::Running) {
        return Ok(());
    }
    auth.permit(instance)?;
    match handle.start(true).await {
        Ok(_) => Ok(()),
        Err(error) if error.code == ErrorCode::Cancelled => Err(not_running(instance)),
        Err(error) => Err(error),
    }
}

pub(crate) fn not_running(instance: &Instance) -> ApiError {
    ApiError::new(ErrorCode::InstanceNotRunning, "Linux is not running")
        .with_param("account", instance.command())
}
