//! `POST /v1/live` (docs/live-activity.md §3.1): this computer's sealed summary for each of the
//! member's iPhones. The server keeps the latest per phone and computer and drives the Live
//! Activity from them; neither it nor this side's logs see what a summary says.

use std::fmt;
use std::time::Duration;

use cm_remote::{ComputerId, DeviceId};
use serde::{Deserialize, Serialize};

/// The most phones one submission names.
pub(crate) const MAX_LIVE_PHONES: usize = 8;

/// One submission, as the server takes it.
#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct LiveSubmission {
    pub(crate) computer_id: String,
    pub(crate) seq: u64,
    pub(crate) active: bool,
    pub(crate) urgent: bool,
    pub(crate) phones: Vec<LivePhone>,
}

#[derive(Clone, PartialEq, Eq, Serialize)]
pub(crate) struct LivePhone {
    pub(crate) device: String,
    /// The sealed summary; `None` asks the server to drop this computer's for the phone.
    pub(crate) state: Option<String>,
}

impl LiveSubmission {
    pub(crate) fn new(
        computer: ComputerId,
        seq: u64,
        active: bool,
        urgent: bool,
        phones: Vec<(DeviceId, Option<String>)>,
    ) -> Self {
        Self {
            computer_id: computer.to_string(),
            seq,
            active,
            urgent,
            phones: phones
                .into_iter()
                .map(|(device, state)| LivePhone {
                    device: device.to_string(),
                    state,
                })
                .collect(),
        }
    }

    /// How many bytes of sealed state it carries, for the logs.
    pub(crate) fn state_bytes(&self) -> usize {
        self.phones
            .iter()
            .filter_map(|phone| phone.state.as_ref())
            .map(String::len)
            .sum()
    }
}

/// Leaves out the states and the computer.
impl fmt::Debug for LiveSubmission {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("LiveSubmission")
            .field("seq", &self.seq)
            .field("active", &self.active)
            .field("urgent", &self.urgent)
            .field("phones", &self.phones.len())
            .finish_non_exhaustive()
    }
}

/// What the server did with each phone's state.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub(crate) struct LiveAnswer {
    #[serde(default)]
    pub(crate) phones: Vec<LiveResult>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub(crate) struct LiveResult {
    pub(crate) device: String,
    /// `stored`, `ignored` (the phone has no Live Activity on) or `notFound`.
    pub(crate) result: String,
}

/// Why the server did not take a submission.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LiveRefusal {
    /// The server has no such path: it is older than the Live Activity.
    Unsupported,
    /// Phone remote control or the Live Activity is off at the server; try after this long.
    Off(Duration),
    RateLimited(Duration),
    /// Another computer sent with this computer id lately.
    ComputerIdTaken,
    /// Anything else, such as no connection.
    Other,
}

/// When the server's switch is off and says nothing of when to try again.
const OFF_RETRY: Duration = Duration::from_secs(60 * 60);
const RATE_RETRY: Duration = Duration::from_secs(60);
/// The longest wait a server's answer may ask for.
const MAX_RETRY: Duration = Duration::from_secs(24 * 60 * 60);

impl LiveRefusal {
    /// From the server's error code and its `retryAfter` in seconds.
    pub(crate) fn of(code: Option<&str>, retry_after: Option<&str>) -> Self {
        let retry = retry_after
            .and_then(|seconds| seconds.parse::<u64>().ok())
            .map(|seconds| Duration::from_secs(seconds).min(MAX_RETRY));
        match code {
            Some("not_found") => Self::Unsupported,
            Some("live_activity_off" | "phone_remote_off") => Self::Off(retry.unwrap_or(OFF_RETRY)),
            Some("rate_limited") => Self::RateLimited(retry.unwrap_or(RATE_RETRY)),
            Some("computer_id_taken") => Self::ComputerIdTaken,
            _ => Self::Other,
        }
    }

    pub(crate) fn code(self) -> &'static str {
        match self {
            Self::Unsupported => "not_found",
            Self::Off(_) => "off",
            Self::RateLimited(_) => "rate_limited",
            Self::ComputerIdTaken => "computer_id_taken",
            Self::Other => "other",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_body_is_what_the_server_takes_and_debug_says_nothing() {
        let computer = ComputerId::from_bytes([0xa0; 16]);
        let submission = LiveSubmission::new(
            computer,
            7,
            true,
            false,
            vec![
                (
                    DeviceId::from_bytes([1; 16]),
                    Some("sealed-state".to_owned()),
                ),
                (DeviceId::from_bytes([2; 16]), None),
            ],
        );
        let body = serde_json::to_value(&submission).unwrap();
        assert_eq!(body["computerId"], computer.to_string());
        assert_eq!(body["seq"], 7);
        assert_eq!(body["active"], true);
        assert_eq!(body["urgent"], false);
        assert_eq!(body["phones"][0]["state"], "sealed-state");
        assert!(body["phones"][1]["state"].is_null());
        assert_eq!(
            body["phones"][1]["device"],
            DeviceId::from_bytes([2; 16]).to_string()
        );
        let shown = format!("{submission:?}");
        assert!(!shown.contains("sealed") && !shown.contains(&computer.to_string()));
        assert_eq!(submission.state_bytes(), 12);
    }

    #[test]
    fn refusals_say_how_long_to_wait() {
        assert_eq!(
            LiveRefusal::of(Some("not_found"), None),
            LiveRefusal::Unsupported
        );
        assert_eq!(
            LiveRefusal::of(Some("live_activity_off"), Some("3600")),
            LiveRefusal::Off(Duration::from_secs(3600))
        );
        assert_eq!(
            LiveRefusal::of(Some("phone_remote_off"), None),
            LiveRefusal::Off(OFF_RETRY)
        );
        assert_eq!(
            LiveRefusal::of(Some("rate_limited"), Some("12")),
            LiveRefusal::RateLimited(Duration::from_secs(12))
        );
        assert_eq!(
            LiveRefusal::of(Some("rate_limited"), Some("999999999")),
            LiveRefusal::RateLimited(MAX_RETRY)
        );
        assert_eq!(
            LiveRefusal::of(Some("computer_id_taken"), None),
            LiveRefusal::ComputerIdTaken
        );
        assert_eq!(LiveRefusal::of(None, None), LiveRefusal::Other);
    }
}
