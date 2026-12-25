//! A chat message's attached files, written into an account's Linux.

use bytes::Bytes;
use cm_proto::ApiError;

use super::{RealAccount, mapping};

impl RealAccount {
    pub(crate) async fn save_attachment(
        &self,
        folder: &str,
        name: &str,
        content: Bytes,
    ) -> Result<String, ApiError> {
        self.runtime
            .save_attachment(folder, name, content)
            .await
            .map_err(|error| mapping::instance_error(error, &self.command()))
    }
}
