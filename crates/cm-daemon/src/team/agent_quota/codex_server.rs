//! What `codex app-server` answers to `account/rateLimits/read` (`agents/codex_limits.rs`),
//! as windows. The answer (Codex 0.163, its generated protocol types): `rateLimits`, the
//! account's `codex` bucket, and `rateLimitsByLimitId`, every bucket by its `limitId`; each
//! bucket has a `primary` and a `secondary` window of `{usedPercent, windowDurationMins,
//! resetsAt}` (epoch seconds) and `rateLimitReachedType` once a limit is reached;
//! `ordinaryUsageAllowed` false means the account may not run now, whatever the shares say.
//! Only the `codex` bucket counts, as with Codex's records (`codex_records`). Credits left in
//! the bucket's `credits` carry the account past its windows: then none limits it.
//!
//! An account's own Codex (`crate::codex::reading`) answers the same, and reads it with the
//! pieces here.

use cm_proto::TeamQuotaSource;
use jiff::Timestamp;
use serde_json::Value;

use super::window::{Snapshot, Window, number_of, runs_on_credits, time_of};

/// Where a bucket has its windows. Which window one is goes by its length.
pub(crate) const PLACES: [&str; 2] = ["primary", "secondary"];

/// The windows the answer `result` gives, observed at `observed_at`; `None` without any.
pub(crate) fn snapshot_of(result: &Value, observed_at: Timestamp) -> Option<Snapshot> {
    let bucket = bucket_of(result)?;
    let mut windows: Vec<Window> = Vec::new();
    for place in PLACES {
        let Some(window) = bucket.get(place).and_then(window_of) else {
            continue;
        };
        if windows.iter().all(|kept| kept.kind() != window.kind()) {
            windows.push(window);
        }
    }
    if windows.is_empty() {
        return None;
    }
    let on_credits = runs_on_credits(bucket.get("credits"));
    if on_credits {
        for window in &mut windows {
            window.is_limited = false;
        }
    }
    let is_reached = !on_credits && says_reached(result, bucket);
    let shares = windows
        .iter()
        .map(|window| (window.used_percent, window.minutes));
    if is_reached
        && windows.iter().all(|window| !window.is_limited)
        && let Some(at) = fullest(shares)
    {
        windows[at].is_limited = true;
    }
    windows.sort_by_key(|window| window.minutes);
    Some(Snapshot::new(
        TeamQuotaSource::AgentCommand,
        observed_at,
        windows,
    ))
}

/// The account's own bucket.
pub(crate) fn bucket_of(result: &Value) -> Option<&Value> {
    result
        .get("rateLimitsByLimitId")
        .and_then(|buckets| buckets.get("codex"))
        .filter(|bucket| bucket.is_object())
        .or_else(|| {
            let bucket = result
                .get("rateLimits")
                .filter(|bucket| bucket.is_object())?;
            let is_codex = match bucket.get("limitId") {
                None | Some(Value::Null) => true,
                Some(id) => id.as_str() == Some("codex"),
            };
            is_codex.then_some(bucket)
        })
}

/// Whether Codex says that a limit is reached; it does not say which.
pub(crate) fn says_reached(result: &Value, bucket: &Value) -> bool {
    bucket
        .get("rateLimitReachedType")
        .is_some_and(Value::is_string)
        || result.get("ordinaryUsageAllowed") == Some(&Value::Bool(false))
}

/// Which of the windows, each by its share used and its length, is the one waited for when
/// Codex says that a limit is reached but not which: the fullest, the longer on a tie.
pub(crate) fn fullest(windows: impl Iterator<Item = (f64, Option<u32>)>) -> Option<usize> {
    let fullest = windows.enumerate().max_by(|(_, first), (_, second)| {
        first.0.total_cmp(&second.0).then(first.1.cmp(&second.1))
    });
    fullest.map(|(at, _)| at)
}

/// What a bucket says of one window, each part where it can be read.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct WindowFields {
    /// Share used, 0–100.
    pub(crate) used: Option<f64>,
    pub(crate) minutes: Option<u32>,
    pub(crate) resets_at: Option<Timestamp>,
}

impl WindowFields {
    pub(crate) fn of(window: &Value) -> Self {
        let minutes = window.get("windowDurationMins").and_then(Value::as_u64);
        Self {
            used: window.get("usedPercent").and_then(number_of),
            minutes: minutes
                .and_then(|minutes| u32::try_from(minutes).ok())
                .filter(|minutes| *minutes > 0),
            resets_at: window.get("resetsAt").and_then(time_of),
        }
    }
}

fn window_of(value: &Value) -> Option<Window> {
    let fields = WindowFields::of(value);
    Some(Window::new(
        Some(fields.minutes?),
        None,
        fields.used?,
        fields.resets_at,
    ))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn now() -> Timestamp {
        Timestamp::from_second(1_794_338_773).unwrap()
    }

    #[test]
    fn reads_the_codex_buckets_two_windows() {
        let result = json!({
            "ordinaryUsageAllowed": true,
            "rateLimits": {
                "limitId": "codex", "limitName": null, "normalModelSlug": null,
                "primary": {"usedPercent": 6.0, "windowDurationMins": 300, "resetsAt": 1_794_354_000},
                "secondary": {"usedPercent": 23.0, "windowDurationMins": 10_080, "resetsAt": 1_794_897_479},
                "credits": null, "individualLimit": null, "spendControlReached": null,
                "planType": "pro", "rateLimitReachedType": null,
            },
            "rateLimitsByLimitId": null,
            "rateLimitResetCredits": null, "accountId": null, "rateLimitUpsell": null,
        });
        let snapshot = snapshot_of(&result, now()).unwrap();
        assert_eq!(snapshot.source, TeamQuotaSource::AgentCommand);
        let kinds: Vec<(String, u8)> = snapshot
            .windows
            .iter()
            .map(|window| (window.kind(), window.percent()))
            .collect();
        assert_eq!(
            kinds,
            [("five_hour".to_owned(), 6), ("seven_day".to_owned(), 23)]
        );
        assert_eq!(
            snapshot.windows[1].resets_at,
            Timestamp::from_second(1_794_897_479).ok()
        );
        assert!(snapshot.windows.iter().all(|window| !window.is_limited));
    }

    #[test]
    fn the_codex_bucket_by_id_wins_and_other_buckets_are_left_out() {
        let result = json!({
            "rateLimits": {
                "limitId": "premium",
                "primary": {"usedPercent": 99.0, "windowDurationMins": 300, "resetsAt": null},
            },
            "rateLimitsByLimitId": {
                "premium": {"primary": {"usedPercent": 99.0, "windowDurationMins": 300}},
                "codex": {
                    "limitId": "codex",
                    "primary": {"usedPercent": 40.0, "windowDurationMins": 10_080, "resetsAt": 1_794_897_479},
                    "secondary": null,
                },
            },
        });
        let snapshot = snapshot_of(&result, now()).unwrap();
        assert_eq!(snapshot.windows.len(), 1);
        assert_eq!(snapshot.windows[0].kind(), "seven_day");
        let premium_only = json!({"rateLimits": {
            "limitId": "premium",
            "primary": {"usedPercent": 1.0, "windowDurationMins": 300},
        }});
        assert_eq!(snapshot_of(&premium_only, now()), None);
    }

    #[test]
    fn a_reached_limit_marks_the_fullest_window_even_below_a_hundred() {
        let result = json!({
            "ordinaryUsageAllowed": false,
            "rateLimits": {
                "limitId": "codex",
                "primary": {"usedPercent": 97.0, "windowDurationMins": 300, "resetsAt": 1_794_354_000},
                "secondary": {"usedPercent": 60.0, "windowDurationMins": 10_080, "resetsAt": 1_794_897_479},
                "rateLimitReachedType": "rate_limit_reached",
            },
        });
        let snapshot = snapshot_of(&result, now()).unwrap();
        assert!(snapshot.windows[0].is_limited);
        assert!(!snapshot.windows[1].is_limited);
    }

    #[test]
    fn credits_left_carry_the_account_past_a_full_window() {
        let result = json!({
            "ordinaryUsageAllowed": false,
            "rateLimits": {
                "limitId": "codex",
                "primary": {"usedPercent": 100.0, "windowDurationMins": 300, "resetsAt": 1_794_354_000},
                "secondary": {"usedPercent": 100.0, "windowDurationMins": 10_080, "resetsAt": 1_794_897_479},
                "rateLimitReachedType": "rate_limit_reached",
                "credits": {"hasCredits": true, "unlimited": false, "balance": "120"},
            },
        });
        let snapshot = snapshot_of(&result, now()).unwrap();
        assert!(snapshot.windows.iter().all(|window| !window.is_limited));
        assert_eq!(snapshot.windows[0].percent(), 100);
        let spent = json!({"rateLimits": {
            "primary": {"usedPercent": 100.0, "windowDurationMins": 300},
            "credits": {"hasCredits": false, "unlimited": false},
        }});
        assert!(snapshot_of(&spent, now()).unwrap().windows[0].is_limited);
    }

    #[test]
    fn windows_without_a_length_or_a_share_are_skipped() {
        let result = json!({"rateLimits": {
            "limitId": null,
            "primary": {"usedPercent": 0.0, "windowDurationMins": 0, "resetsAt": 1},
            "secondary": {"usedPercent": "x", "windowDurationMins": 10_080},
        }});
        assert_eq!(snapshot_of(&result, now()), None);
        assert_eq!(snapshot_of(&json!({}), now()), None);
        assert_eq!(snapshot_of(&json!({"rateLimits": null}), now()), None);
    }
}
