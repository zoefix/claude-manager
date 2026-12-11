//! What phone remote control needs from the account server, through the daemon's one sign-in
//! (`crate::auth`): the access token for the relay, phone sign-in codes and the member's
//! devices. Tests put a fake in its place.

use std::sync::Arc;

use async_trait::async_trait;
use cm_proto::ApiError;
use cm_remote::DeviceId;
use jiff::Timestamp;
use serde::Deserialize;
use tokio::sync::watch;
use url::Url;
use zeroize::{Zeroize, Zeroizing};

use super::live::send::{LiveAnswer, LiveRefusal, LiveSubmission};
use super::push::send::{OutgoingPush, PushRefusal};
use crate::auth::Auth;
use crate::auth::client::Call;

/// The server lists at most this many devices; a list this long may be cut short.
pub(crate) const MAX_LISTED_DEVICES: usize = 200;

/// Who is signed in, as far as phone remote control cares.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Member {
    /// `None` while nobody is signed in; `Some(None)` until the server has said who.
    pub(crate) user: Option<Option<String>>,
}

impl Member {
    pub(crate) fn is_signed_in(&self) -> bool {
        self.user.is_some()
    }
}

/// A one-time code a phone signs in with, as the server issued it. The code is a secret.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SignInCode {
    code: String,
    pub(crate) expires_at: Timestamp,
}

impl SignInCode {
    #[cfg(test)]
    pub(crate) fn new(code: &str, expires_at: Timestamp) -> Self {
        Self {
            code: code.to_owned(),
            expires_at,
        }
    }

    pub(crate) fn code(&self) -> &str {
        &self.code
    }
}

impl Drop for SignInCode {
    fn drop(&mut self) {
        self.code.zeroize();
    }
}

/// One of the member's devices.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct MemberDevice {
    pub(crate) id: String,
    /// `computer` or `phone`.
    #[serde(default)]
    pub(crate) kind: Option<String>,
    #[serde(default)]
    pub(crate) signed_in: bool,
}

#[derive(Deserialize)]
struct Devices {
    devices: Vec<MemberDevice>,
}

#[async_trait]
pub(crate) trait MemberServer: Send + Sync {
    fn member(&self) -> Member;
    /// Bumped whenever the sign-in changes; `None` without an account server.
    fn changes(&self) -> Option<watch::Receiver<u64>>;
    /// The server's base URL; `None` without an account server.
    fn url(&self) -> Option<Url>;
    /// This computer's device id at the server.
    fn device(&self) -> Option<DeviceId>;
    /// What this computer is called at the server, for a newly paired phone.
    fn computer_name(&self) -> String;
    /// A valid access token other than `stale`, which the server just refused.
    async fn access(&self, stale: Option<&str>) -> Result<Zeroizing<String>, ApiError>;
    async fn create_sign_in_code(&self) -> Result<SignInCode, ApiError>;
    async fn delete_sign_in_code(&self) -> Result<(), ApiError>;
    async fn devices(&self) -> Result<Vec<MemberDevice>, ApiError>;
    async fn remove_device(&self, device: DeviceId) -> Result<(), ApiError>;
    /// `POST /v1/push`: one sealed notification for one phone.
    async fn push(&self, push: &OutgoingPush) -> Result<(), PushRefusal>;
    /// `POST /v1/live`: this computer's sealed Live Activity summary for each iPhone.
    async fn live(&self, submission: LiveSubmission) -> Result<LiveAnswer, LiveRefusal>;
}

/// The daemon's own sign-in.
pub(crate) struct AuthServer(pub(crate) Arc<Auth>);

#[async_trait]
impl MemberServer for AuthServer {
    fn member(&self) -> Member {
        Member {
            user: self.0.signed_in_user(),
        }
    }

    fn changes(&self) -> Option<watch::Receiver<u64>> {
        self.0.watch_changes()
    }

    fn url(&self) -> Option<Url> {
        self.0.server().map(|config| config.url().clone())
    }

    fn device(&self) -> Option<DeviceId> {
        self.0.device_id().and_then(|id| DeviceId::parse(&id).ok())
    }

    fn computer_name(&self) -> String {
        self.0.device_name().unwrap_or_default()
    }

    async fn access(&self, stale: Option<&str>) -> Result<Zeroizing<String>, ApiError> {
        self.0.relay_access(stale).await
    }

    async fn create_sign_in_code(&self) -> Result<SignInCode, ApiError> {
        self.0
            .authed(Call::post(
                "/v1/phone/sign-in-codes",
                &serde_json::Map::new(),
            ))
            .await
    }

    async fn delete_sign_in_code(&self) -> Result<(), ApiError> {
        self.0
            .authed_bytes(Call::delete("/v1/phone/sign-in-codes/current"))
            .await
            .map(drop)
    }

    async fn devices(&self) -> Result<Vec<MemberDevice>, ApiError> {
        let devices: Devices = self.0.authed(Call::get("/v1/devices")).await?;
        Ok(devices.devices)
    }

    async fn remove_device(&self, device: DeviceId) -> Result<(), ApiError> {
        self.0
            .authed_bytes(Call::delete(format!("/v1/devices/{device}")))
            .await
            .map(drop)
    }

    async fn push(&self, push: &OutgoingPush) -> Result<(), PushRefusal> {
        self.0
            .authed_detailed(Call::post("/v1/push", push))
            .await
            .map(drop)
            .map_err(|refusal| PushRefusal::of(refusal.code.as_deref()))
    }

    async fn live(&self, submission: LiveSubmission) -> Result<LiveAnswer, LiveRefusal> {
        let bytes = self
            .0
            .authed_detailed(Call::post("/v1/live", &submission))
            .await
            .map_err(|refusal| {
                LiveRefusal::of(refusal.code.as_deref(), refusal.param("retryAfter"))
            })?;
        // What it did with each phone is only counted: an answer not understood is no refusal.
        Ok(serde_json::from_slice(&bytes).unwrap_or_default())
    }
}
