//! The keys this computer's own `ssh` may sign in to an account's Linux with.

use cm_proto::ApiError;

use super::{RealAccount, mapping};

impl RealAccount {
    /// Makes `keys` the only ones of Claude Manager's local access in Linux; never starts it.
    pub(crate) async fn set_local_ssh_keys(&self, keys: &[String]) -> Result<(), ApiError> {
        self.runtime
            .set_local_ssh_keys(keys)
            .await
            .map_err(|error| mapping::instance_error(error, &self.command()))
    }
}
