//! The account's Codex in its Linux.

use cm_instance::CodexInstall;
use cm_proto::ApiError;
use tokio::sync::watch;

use super::{RealAccount, mapping};
use crate::chat::codex::program::{self, RelayRole};
use crate::mcp::{self, GuestPipe, ToGuest};

impl RealAccount {
    pub(crate) fn codex_install(&self) -> watch::Receiver<CodexInstall> {
        self.runtime.codex()
    }

    pub(crate) async fn codex_ready(&self) -> Result<(), ApiError> {
        self.runtime
            .codex_ready()
            .await
            .map_err(|error| mapping::instance_error(error, &self.command()))
    }

    pub(crate) async fn codex_ready_in(&self, folder: &str) -> Result<(), ApiError> {
        self.runtime
            .codex_ready_in(folder)
            .await
            .map_err(|error| mapping::instance_error(error, &self.command()))
    }

    pub(crate) async fn codex_relay(&self) -> Result<GuestPipe, ApiError> {
        let argv = ["python3", "-I", "-c", program::LOADER].map(str::to_owned);
        let session = self
            .runtime
            .open_service(argv.into())
            .await
            .map_err(|error| mapping::instance_error(error, &self.command()))?;
        let pipe = mcp::from_session(session, "codex relay");
        for line in program::opening(RelayRole::Account, "/", None, None) {
            // One that ended already shows on its output.
            let _ = pipe.input.send(ToGuest::Data(line.into())).await;
        }
        Ok(pipe)
    }

    pub(crate) async fn rest_codex(&self) -> bool {
        self.runtime.rest_codex().await.unwrap_or_else(|error| {
            let account = self.command();
            let code = mapping::instance_error(error, &account).code;
            tracing::debug!(%account, %code, "could not end Codex's service");
            // Nobody said that somebody uses it.
            true
        })
    }

    pub(crate) fn want_codex(&self) {
        self.runtime.want_codex();
    }

    pub(crate) async fn remove_codex(&self, deletes_records: bool) -> Result<(), ApiError> {
        self.runtime
            .remove_codex(deletes_records)
            .await
            .map_err(|error| mapping::instance_error(error, &self.command()))
    }
}
