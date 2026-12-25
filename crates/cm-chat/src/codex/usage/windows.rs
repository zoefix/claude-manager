//! The account's limits as `account/rateLimits/updated` tells them: two windows of time, each
//! with how much of it is used.

use cm_chat_proto::Timestamp;
use cm_chat_proto::desktop::{DesktopRateLimit, DesktopUsageLimit};
use serde_json::Value;

use crate::codex::wire::{seconds, text};

const FULL: f64 = 100.0;
const HOUR: u64 = 60;
const DAY: u64 = 24 * HOUR;

#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct Windows {
    primary: Window,
    secondary: Window,
}

#[derive(Debug, Clone, Default, PartialEq)]
struct Window {
    minutes: Option<u64>,
    percent: Option<f64>,
    resets_at: Option<Timestamp>,
}

impl Windows {
    /// `limits`: `{limitId, primary, secondary, …}`, null where nothing changed. A model with a
    /// limit of its own has it told the same way, under another id: it is not the account's.
    pub(super) fn hear(&mut self, limits: &Value) {
        if text(limits, "limitId").is_some_and(|id| id != "codex") {
            return;
        }
        if let Some(told) = limits.get("primary") {
            self.primary.hear(told);
        }
        if let Some(told) = limits.get("secondary") {
            self.secondary.hear(told);
        }
    }

    pub(super) fn view(&self) -> Vec<DesktopRateLimit> {
        let mut limits: Vec<DesktopRateLimit> = Vec::new();
        for window in [&self.primary, &self.secondary] {
            let Some((kind, percent_used)) = window.kind().zip(window.percent) else {
                continue;
            };
            // The desktop tells them apart by their kind.
            if limits.iter().all(|known| known.kind != kind) {
                limits.push(DesktopRateLimit {
                    kind,
                    percent_used,
                    resets_at: window.resets_at.map(|at| at.to_string()),
                });
            }
        }
        limits
    }

    /// Of the windows that are used up and not over yet, the one that ends last.
    pub(super) fn used_up(&self, now: Timestamp) -> Option<DesktopUsageLimit> {
        [&self.primary, &self.secondary]
            .into_iter()
            .filter(|window| window.is_used_up(now))
            .max_by_key(|window| window.resets_at)
            .map(|window| DesktopUsageLimit {
                window: window.kind(),
                resets_at: window.resets_at,
            })
    }
}

impl Window {
    /// One of another length is another window: nothing of the one before holds for it.
    fn hear(&mut self, told: &Value) {
        let minutes = told.get("windowDurationMins").and_then(Value::as_u64);
        if let (Some(before), Some(now)) = (self.minutes, minutes)
            && before != now
        {
            *self = Self::default();
        }
        let percent = told.get("usedPercent").and_then(Value::as_f64);
        self.minutes = minutes.or(self.minutes);
        self.percent = percent.map(|used| used.clamp(0.0, FULL)).or(self.percent);
        self.resets_at = seconds(told, "resetsAt").or(self.resets_at);
    }

    /// Its name for the desktop, which has words of its own for the first two. The server's
    /// lengths may be off by a few minutes.
    fn kind(&self) -> Option<String> {
        let minutes = self.minutes.filter(|minutes| *minutes > 0)?;
        let whole = |unit: u64| {
            let is_whole = minutes > unit && minutes.is_multiple_of(unit);
            is_whole.then_some(minutes / unit)
        };
        Some(match (minutes, whole(DAY), whole(HOUR)) {
            (290..=310, ..) => "five_hour".to_owned(),
            (10_000..=10_160, ..) => "seven_day".to_owned(),
            (_, Some(days), _) => format!("{days}_days"),
            (_, None, Some(hours)) => format!("{hours}_hours"),
            (_, None, None) => format!("{minutes}_minutes"),
        })
    }

    fn is_used_up(&self, now: Timestamp) -> bool {
        self.percent.is_some_and(|percent| percent >= FULL)
            && self.resets_at.is_none_or(|at| at > now)
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;
    use serde_json::json;

    use super::*;

    const NOW: i64 = 1_798_021_712;
    const SOON: i64 = 1_798_025_311;
    const LATER: i64 = 1_798_111_711;

    fn window(percent: u64, minutes: u64, resets_at: i64) -> Value {
        json!({ "usedPercent": percent, "windowDurationMins": minutes, "resetsAt": resets_at })
    }

    /// The server's `rateLimits`, most of which it leaves null.
    fn limits(primary: &Value, secondary: &Value) -> Value {
        json!({
            "limitId": "codex",
            "limitName": null,
            "normalModelSlug": null,
            "primary": primary,
            "secondary": secondary,
            "credits": null,
            "individualLimit": null,
            "spendControlReached": null,
            "planType": null,
            "rateLimitReachedType": null,
        })
    }

    fn heard(told: &[Value]) -> Windows {
        let mut windows = Windows::default();
        for limits in told {
            windows.hear(limits);
        }
        windows
    }

    fn shown(windows: &Windows) -> Vec<(String, f64, Option<String>)> {
        let view = windows.view().into_iter();
        view.map(|limit| (limit.kind, limit.percent_used, limit.resets_at))
            .collect()
    }

    fn time(second: i64) -> Timestamp {
        Timestamp::from_second(second).unwrap()
    }

    fn used_up(windows: &Windows) -> Option<(Option<String>, Option<Timestamp>)> {
        let limit = windows.used_up(time(NOW))?;
        Some((limit.window, limit.resets_at))
    }

    #[test]
    fn keeps_what_the_server_leaves_out() {
        let first = limits(&window(100, 300, SOON), &window(41, 10_080, LATER));
        let nothing = limits(&Value::Null, &Value::Null);
        let mut windows = heard(&[first, nothing]);
        let five_hours = Some("2026-12-23T11:28:31Z".to_owned());
        let week = Some("2026-12-24T11:28:31Z".to_owned());
        assert_eq!(
            shown(&windows),
            [
                ("five_hour".to_owned(), 100.0, five_hours),
                ("seven_day".to_owned(), 41.0, week.clone()),
            ]
        );
        windows.hear(&json!({ "primary": { "usedPercent": 3, "resetsAt": LATER } }));
        assert_eq!(
            shown(&windows),
            [
                ("five_hour".to_owned(), 3.0, week.clone()),
                ("seven_day".to_owned(), 41.0, week),
            ]
        );
    }

    #[test]
    fn a_window_of_another_length_begins_anew() {
        let first = limits(&window(100, 300, SOON), &Value::Null);
        let other = json!({ "primary": { "usedPercent": 7, "windowDurationMins": 43_200 } });
        assert_eq!(
            shown(&heard(&[first, other])),
            [("30_days".to_owned(), 7.0, None)]
        );
    }

    #[test]
    fn leaves_out_the_limit_of_one_model() {
        let mut other = limits(&window(100, 60, SOON), &Value::Null);
        other["limitId"] = json!("codex_other");
        let windows = heard(&[other]);
        assert_eq!(shown(&windows), []);
        assert_eq!(used_up(&windows), None);
    }

    #[test]
    fn names_a_window_by_its_length() {
        for (minutes, kind) in [
            (300, "five_hour"),
            (299, "five_hour"),
            (10_080, "seven_day"),
            (10_079, "seven_day"),
            (43_200, "30_days"),
            (1_440, "24_hours"),
            (120, "2_hours"),
            (90, "90_minutes"),
            (60, "60_minutes"),
        ] {
            let windows = heard(&[limits(&window(5, minutes, SOON), &Value::Null)]);
            let kinds: Vec<String> = shown(&windows).into_iter().map(|(kind, ..)| kind).collect();
            assert_eq!(kinds, [kind]);
        }
    }

    #[test]
    fn shows_one_window_of_each_kind_and_none_without_a_length() {
        let twice = limits(&window(5, 300, SOON), &window(6, 300, LATER));
        assert_eq!(heard(&[twice]).view().len(), 1);
        for odd in [
            json!({ "usedPercent": 5, "resetsAt": SOON }),
            json!({ "usedPercent": 5, "windowDurationMins": 0 }),
            json!({ "usedPercent": 5, "windowDurationMins": -300 }),
            json!({ "windowDurationMins": 300 }),
            json!("text"),
        ] {
            assert_eq!(heard(&[limits(&odd, &Value::Null)]).view(), [], "{odd}");
        }
    }

    #[test]
    fn keeps_a_percentage_within_its_bounds() {
        for (given, used) in [(json!(250), 100.0), (json!(-3), 0.0), (json!(64.5), 64.5)] {
            let told = json!({ "usedPercent": given, "windowDurationMins": 300 });
            let windows = heard(&[limits(&told, &Value::Null)]);
            assert_eq!(shown(&windows), [("five_hour".to_owned(), used, None)]);
        }
    }

    #[test]
    fn waits_for_the_last_of_the_windows_that_are_used_up() {
        let both = limits(&window(100, 300, SOON), &window(100, 10_080, LATER));
        let week = (Some("seven_day".to_owned()), Some(time(LATER)));
        assert_eq!(used_up(&heard(&[both])), Some(week));

        let one = limits(&window(100, 300, SOON), &window(41, 10_080, LATER));
        let five_hours = (Some("five_hour".to_owned()), Some(time(SOON)));
        assert_eq!(used_up(&heard(&[one])), Some(five_hours));

        let none = limits(&window(99, 300, SOON), &window(41, 10_080, LATER));
        assert_eq!(used_up(&heard(&[none])), None);
    }

    #[test]
    fn a_window_that_is_over_keeps_nobody_waiting() {
        let over = limits(&window(100, 300, NOW), &window(41, 10_080, LATER));
        assert_eq!(used_up(&heard(&[over])), None);
        let untold = json!({ "primary": { "usedPercent": 100, "windowDurationMins": 300 } });
        assert_eq!(
            used_up(&heard(&[untold])),
            Some((Some("five_hour".to_owned()), None))
        );
    }
}
