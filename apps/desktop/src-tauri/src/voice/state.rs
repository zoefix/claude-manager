//! What the windows hear about voice input: `voice://state`, `voice://insert` and
//! `voice://access` (`docs/voice-input.md` 〈殼與介面之間〉). The capsule, which may not listen
//! to events, gets the same state pushed into its page (`overlay`).

use std::collections::BTreeMap;

use cm_proto::ApiError;
use serde::Serialize;

pub(crate) const STATE_EVENT: &str = "voice://state";
pub(crate) const INSERT_EVENT: &str = "voice://insert";
pub(crate) const ACCESS_EVENT: &str = "voice://access";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Phase {
    Idle,
    Recording,
    Transcribing,
    Polishing,
    Inserting,
    Done,
    Failed,
    Cancelled,
}

impl Phase {
    /// A recording or its processing is under way.
    pub(crate) fn is_busy(self) -> bool {
        matches!(
            self,
            Self::Recording | Self::Transcribing | Self::Polishing | Self::Inserting
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum TargetKind {
    /// The chat composer in the app's own main window.
    Composer,
    /// Another app, which gets the text pasted.
    App,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Reason {
    MicrophoneRequested,
    MicrophoneDenied,
    MicrophoneMissing,
    MicrophoneSilent,
    MicrophoneFailed,
    Service,
    SecureInput,
    ElevatedTarget,
    TargetGone,
    AccessibilityDenied,
    PasteFailed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Failure {
    pub(crate) reason: Reason,
    pub(crate) code: Option<String>,
    pub(crate) message: Option<String>,
    pub(crate) params: BTreeMap<String, String>,
}

impl Failure {
    pub(crate) fn new(reason: Reason) -> Self {
        Self {
            reason,
            code: None,
            message: None,
            params: BTreeMap::new(),
        }
    }

    /// A `voice.*` call the daemon refused.
    pub(crate) fn service(error: ApiError) -> Self {
        Self {
            reason: Reason::Service,
            code: Some(error.code.as_str().to_owned()),
            message: Some(error.message),
            params: error.params,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct VoiceState {
    pub(crate) session: Option<String>,
    pub(crate) phase: Phase,
    pub(crate) target: Option<TargetKind>,
    pub(crate) tab: Option<String>,
    pub(crate) level: f32,
    pub(crate) elapsed_ms: u64,
    pub(crate) text: Option<String>,
    pub(crate) is_polished: Option<bool>,
    pub(crate) polish_error: Option<String>,
    pub(crate) failure: Option<Failure>,
}

impl VoiceState {
    pub(crate) fn idle() -> Self {
        Self {
            session: None,
            phase: Phase::Idle,
            target: None,
            tab: None,
            level: 0.0,
            elapsed_ms: 0,
            text: None,
            is_polished: None,
            polish_error: None,
            failure: None,
        }
    }
}

/// A result for the app's own composer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Insert {
    pub(crate) session: String,
    pub(crate) text: String,
    pub(crate) tab: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Permission {
    Granted,
    Denied,
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    NotDetermined,
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    Restricted,
    Unknown,
    /// Windows has no such permission.
    #[cfg_attr(not(windows), allow(dead_code))]
    NotNeeded,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum HotkeyStatus {
    Off,
    Active,
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    NeedsAccessibility,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct VoiceAccess {
    pub(crate) microphone: Permission,
    pub(crate) accessibility: Permission,
    pub(crate) hotkey: HotkeyStatus,
}

#[cfg(test)]
mod tests {
    use cm_proto::ErrorCode;
    use serde_json::json;

    use super::*;

    #[test]
    fn states_use_the_documented_names() {
        let mut state = VoiceState::idle();
        assert_eq!(
            serde_json::to_value(&state).unwrap(),
            json!({"session": null, "phase": "idle", "target": null, "tab": null, "level": 0.0,
                   "elapsedMs": 0, "text": null, "isPolished": null, "polishError": null,
                   "failure": null})
        );
        state.phase = Phase::Failed;
        state.target = Some(TargetKind::App);
        state.failure = Some(Failure::service(
            ApiError::new(ErrorCode::VoiceNotConfigured, "no key").with_param("part", "asr"),
        ));
        let value = serde_json::to_value(&state).unwrap();
        assert_eq!(value["phase"], "failed");
        assert_eq!(value["target"], "app");
        assert_eq!(
            value["failure"],
            json!({"reason": "service", "code": "voice_not_configured", "message": "no key",
                   "params": {"part": "asr"}})
        );
        assert_eq!(
            serde_json::to_value(Failure::new(Reason::MicrophoneRequested)).unwrap()["reason"],
            "microphone_requested"
        );
        assert_eq!(
            serde_json::to_value(VoiceAccess {
                microphone: Permission::NotDetermined,
                accessibility: Permission::NotNeeded,
                hotkey: HotkeyStatus::NeedsAccessibility,
            })
            .unwrap(),
            json!({"microphone": "notDetermined", "accessibility": "notNeeded",
                   "hotkey": "needsAccessibility"})
        );
    }

    #[test]
    fn every_phase_is_named_as_documented() {
        let names: Vec<String> = [
            Phase::Idle,
            Phase::Recording,
            Phase::Transcribing,
            Phase::Polishing,
            Phase::Inserting,
            Phase::Done,
            Phase::Failed,
            Phase::Cancelled,
        ]
        .iter()
        .map(|phase| {
            serde_json::to_value(phase)
                .unwrap()
                .as_str()
                .unwrap()
                .to_owned()
        })
        .collect();
        let doc = include_str!("../../../../../docs/voice-input.md");
        for name in names {
            assert!(
                doc.contains(&format!("\"{name}\"")),
                "{name} is not in the design"
            );
        }
    }
}
