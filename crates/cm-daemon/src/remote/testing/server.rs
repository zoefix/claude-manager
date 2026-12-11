//! The account server as phone remote control sees it, in memory.

use std::collections::VecDeque;
use std::sync::{Mutex, MutexGuard, PoisonError};

use async_trait::async_trait;
use cm_proto::ApiError;
use cm_remote::DeviceId;
use jiff::{SignedDuration, Timestamp};
use tokio::sync::watch;
use url::Url;
use zeroize::Zeroizing;

use crate::remote::live::send::{LiveAnswer, LiveRefusal, LiveSubmission};
use crate::remote::push::send::{OutgoingPush, PushRefusal};
use crate::remote::server::{MAX_LISTED_DEVICES, Member, MemberDevice, MemberServer, SignInCode};

pub(crate) const USER: &str = "user-zoe";
pub(crate) const SERVER: &str = "http://127.0.0.1:58080";
pub(crate) const COMPUTER: DeviceId = DeviceId::from_bytes([0xc0; 16]);
pub(crate) const CODE: &str = "cmp_AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";

#[derive(Default)]
struct State {
    member: Option<Member>,
    tokens: u32,
    /// Every `stale` token `access` was asked to replace.
    renewed: Vec<String>,
    codes: u32,
    deleted_codes: u32,
    code_failures: VecDeque<ApiError>,
    /// `None`: a list cut short, which proves nothing about any device.
    devices: Option<Vec<MemberDevice>>,
    is_listing_failing: bool,
    listings: u32,
    removed: Vec<DeviceId>,
    is_removal_failing: bool,
    pushes: Vec<OutgoingPush>,
    push_refusals: VecDeque<PushRefusal>,
    lives: Vec<LiveSubmission>,
    live_refusals: VecDeque<LiveRefusal>,
}

pub(crate) struct FakeServer {
    state: Mutex<State>,
    changes: watch::Sender<u64>,
}

impl FakeServer {
    pub(crate) fn signed_in() -> Self {
        let server = Self {
            state: Mutex::default(),
            changes: watch::Sender::new(0),
        };
        server.set_member(Some(USER));
        server
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn set_member(&self, user: Option<&str>) {
        self.state().member = Some(Member {
            user: user.map(|user| Some(user.to_owned())),
        });
        self.changes.send_modify(|count| *count += 1);
    }

    pub(crate) fn sign_out(&self) {
        self.set_member(None);
    }

    pub(crate) fn renewed(&self) -> Vec<String> {
        self.state().renewed.clone()
    }

    /// How many sign-in codes the server issued.
    pub(crate) fn codes(&self) -> u32 {
        self.state().codes
    }

    pub(crate) fn deleted_codes(&self) -> u32 {
        self.state().deleted_codes
    }

    pub(crate) fn fail_next_code(&self, error: ApiError) {
        self.state().code_failures.push_back(error);
    }

    pub(crate) fn set_devices(&self, devices: Vec<(DeviceId, bool)>) {
        self.state().devices = Some(
            devices
                .into_iter()
                .map(|(id, signed_in)| MemberDevice {
                    id: id.to_string(),
                    kind: Some(if id == COMPUTER { "computer" } else { "phone" }.to_owned()),
                    signed_in,
                })
                .collect(),
        );
    }

    /// Adds a device of `kind` to the member's list, which must have been set.
    pub(crate) fn add_device(&self, id: DeviceId, kind: &str) {
        if let Some(devices) = &mut self.state().devices {
            devices.push(MemberDevice {
                id: id.to_string(),
                kind: Some(kind.to_owned()),
                signed_in: true,
            });
        }
    }

    pub(crate) fn fail_listing(&self, is_failing: bool) {
        self.state().is_listing_failing = is_failing;
    }

    /// How many times the member's devices were listed.
    pub(crate) fn listings(&self) -> u32 {
        self.state().listings
    }

    pub(crate) fn removed(&self) -> Vec<DeviceId> {
        self.state().removed.clone()
    }

    pub(crate) fn fail_removals(&self) {
        self.state().is_removal_failing = true;
    }

    /// Every push the server took, oldest first.
    pub(crate) fn pushes(&self) -> Vec<OutgoingPush> {
        self.state().pushes.clone()
    }

    pub(crate) fn refuse_next_push(&self, refusal: PushRefusal) {
        self.state().push_refusals.push_back(refusal);
    }

    pub(crate) fn allow_removals(&self) {
        self.state().is_removal_failing = false;
    }

    /// Every Live Activity submission the server was sent, refused ones too, oldest first.
    pub(crate) fn lives(&self) -> Vec<LiveSubmission> {
        self.state().lives.clone()
    }

    pub(crate) fn refuse_next_live(&self, refusal: LiveRefusal) {
        self.state().live_refusals.push_back(refusal);
    }
}

#[async_trait]
impl MemberServer for FakeServer {
    fn member(&self) -> Member {
        self.state().member.clone().unwrap_or(Member { user: None })
    }

    fn changes(&self) -> Option<watch::Receiver<u64>> {
        Some(self.changes.subscribe())
    }

    fn url(&self) -> Option<Url> {
        Url::parse(SERVER).ok()
    }

    fn device(&self) -> Option<DeviceId> {
        Some(COMPUTER)
    }

    fn computer_name(&self) -> String {
        "Studio\n的 Mac\u{202E}".to_owned()
    }

    async fn access(&self, stale: Option<&str>) -> Result<Zeroizing<String>, ApiError> {
        let mut state = self.state();
        if state
            .member
            .as_ref()
            .is_none_or(|member| !member.is_signed_in())
        {
            return Err(ApiError::new(
                cm_proto::ErrorCode::AuthRequired,
                "signed out",
            ));
        }
        if let Some(stale) = stale {
            state.renewed.push(stale.to_owned());
        }
        state.tokens += 1;
        Ok(Zeroizing::new(format!("secret-token-{}", state.tokens)))
    }

    async fn create_sign_in_code(&self) -> Result<SignInCode, ApiError> {
        let mut state = self.state();
        if let Some(error) = state.code_failures.pop_front() {
            return Err(error);
        }
        state.codes += 1;
        let expires_at = Timestamp::now()
            .checked_add(SignedDuration::from_secs(600))
            .expect("a time");
        Ok(SignInCode::new(CODE, expires_at))
    }

    async fn delete_sign_in_code(&self) -> Result<(), ApiError> {
        self.state().deleted_codes += 1;
        Ok(())
    }

    async fn devices(&self) -> Result<Vec<MemberDevice>, ApiError> {
        let mut state = self.state();
        state.listings += 1;
        if state.is_listing_failing {
            return Err(ApiError::new(
                cm_proto::ErrorCode::ServerUnreachable,
                "down",
            ));
        }
        Ok(state.devices.clone().unwrap_or_else(|| {
            (0..MAX_LISTED_DEVICES)
                .map(|_| MemberDevice {
                    id: "someone else's".to_owned(),
                    kind: Some("phone".to_owned()),
                    signed_in: true,
                })
                .collect()
        }))
    }

    async fn remove_device(&self, device: DeviceId) -> Result<(), ApiError> {
        let mut state = self.state();
        if state.is_removal_failing {
            return Err(ApiError::new(
                cm_proto::ErrorCode::ServerUnreachable,
                "down",
            ));
        }
        if let Some(devices) = &mut state.devices {
            devices.retain(|listed| listed.id != device.to_string());
        }
        state.removed.push(device);
        Ok(())
    }

    async fn push(&self, push: &OutgoingPush) -> Result<(), PushRefusal> {
        let mut state = self.state();
        if let Some(refusal) = state.push_refusals.pop_front() {
            return Err(refusal);
        }
        state.pushes.push(push.clone());
        Ok(())
    }

    async fn live(&self, submission: LiveSubmission) -> Result<LiveAnswer, LiveRefusal> {
        let mut state = self.state();
        state.lives.push(submission);
        match state.live_refusals.pop_front() {
            Some(refusal) => Err(refusal),
            None => Ok(LiveAnswer::default()),
        }
    }
}
