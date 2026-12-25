//! The line a usage limit's notification shows on a phone that cannot word it itself, in the
//! phone's language: which window, and when it is back, in this computer's time zone; the
//! notification's title is the account's name. The desk's notices say it with the same words.

use cm_model::Provider;
use cm_remote::api::{QuotaSpan, quota_model};
use jiff::Timestamp;
use jiff::tz::TimeZone;

use super::words::Language;
use crate::remote::accounts::{AlertEvent, WORKSPACE, whose};

/// A usage window as a sentence names it.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Window<'a> {
    /// Whose it is, where that is to be said.
    pub(crate) provider: Option<Provider>,
    /// Its plain name, such as `five_hour`; [`WORKSPACE`] is what the company or the workspace
    /// allows.
    pub(crate) name: &'a str,
}

impl<'a> Window<'a> {
    /// The one an alert is about: Claude's say nothing of whose they are, as they always did.
    fn of_kind(kind: &'a str) -> Self {
        let (provider, name) = whose(kind);
        Self {
            provider: Some(provider).filter(|provider| !provider.is_claude()),
            name,
        }
    }
}

/// The line for `event` of the limit `window`, with the computer it is on.
pub(crate) fn fallback(
    window: &str,
    event: AlertEvent,
    language: &str,
    computer: &str,
    now: Timestamp,
    zone: &TimeZone,
) -> String {
    let window = Window::of_kind(window);
    let head = line(window, event, Language::of(language), now, zone);
    [head.as_str(), computer]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" · ")
}

/// The same without the computer it is on.
pub(crate) fn line(
    window: Window<'_>,
    event: AlertEvent,
    language: Language,
    now: Timestamp,
    zone: &TimeZone,
) -> String {
    if window.name == WORKSPACE {
        return workspace_line(window.provider, event, language);
    }
    let named = window_name(window, language);
    match event {
        AlertEvent::Reached { until } => {
            let at = when(until, now, zone, language);
            match language {
                Language::TraditionalChinese => format!("{named}用完了，{at}恢復"),
                Language::SimplifiedChinese => format!("{named}用完了，{at}恢复"),
                Language::Japanese => format!("{named}を使い切りました。{at}に回復します"),
                Language::English => format!("{named} reached, back {at}"),
            }
        }
        AlertEvent::ReachedUndated => match language {
            Language::TraditionalChinese | Language::SimplifiedChinese => format!("{named}用完了"),
            Language::Japanese => format!("{named}を使い切りました"),
            Language::English => format!("{named} reached"),
        },
        AlertEvent::Restored => match language {
            Language::TraditionalChinese => format!("{named}恢復了，可以繼續使用"),
            Language::SimplifiedChinese => format!("{named}恢复了，可以继续使用"),
            Language::Japanese => format!("{named}が回復しました"),
            Language::English => format!("{named} is back"),
        },
    }
}

/// No window of the person's own ran out, and nobody says when this one is over.
fn workspace_line(provider: Option<Provider>, event: AlertEvent, language: Language) -> String {
    let is_over = event == AlertEvent::Restored;
    let words = match (language, is_over) {
        (Language::TraditionalChinese, false) => "公司或工作區的上限到了",
        (Language::TraditionalChinese, true) => "公司或工作區的上限解除了，可以繼續使用",
        (Language::SimplifiedChinese, false) => "公司或工作区的上限到了",
        (Language::SimplifiedChinese, true) => "公司或工作区的上限解除了，可以继续使用",
        // What happened comes first: a line with no room for all of it loses its end.
        (Language::Japanese, false) => "上限に達しました（会社またはワークスペース）",
        (Language::Japanese, true) => "上限が解除されました（会社またはワークスペース）",
        (Language::English, false) => "limit reached (company/workspace)",
        (Language::English, true) => "limit lifted (company/workspace)",
    };
    let between = if language == Language::English {
        " "
    } else {
        "："
    };
    match provider {
        Some(provider) => format!("{}{between}{words}", provider.name()),
        None => capitalized(words),
    }
}

pub(crate) fn window_name(window: Window<'_>, language: Language) -> String {
    let named = plain_name(window.name, language);
    let Some(provider) = window.provider.map(Provider::name) else {
        return named;
    };
    let is_ascii = named.starts_with(|first: char| first.is_ascii());
    let space = if is_ascii { " " } else { "" };
    match language {
        Language::TraditionalChinese | Language::SimplifiedChinese => {
            format!("{provider} 的{space}{named}")
        }
        Language::Japanese => format!("{provider} の{space}{named}"),
        Language::English => format!("{provider} {}", uncapitalized(&named)),
    }
}

fn plain_name(window: &str, language: Language) -> String {
    let model = quota_model(window).map(|model| shown_model(&model));
    match (QuotaSpan::of_kind(window), model, language) {
        (QuotaSpan::FiveHour, _, Language::TraditionalChinese) => "5 小時額度".to_owned(),
        (QuotaSpan::FiveHour, _, Language::SimplifiedChinese) => "5 小时额度".to_owned(),
        (QuotaSpan::FiveHour, _, Language::Japanese) => "5 時間の利用枠".to_owned(),
        (QuotaSpan::FiveHour, _, Language::English) => "5-hour limit".to_owned(),
        (QuotaSpan::Weekly, None, Language::TraditionalChinese) => "本週額度".to_owned(),
        (QuotaSpan::Weekly, None, Language::SimplifiedChinese) => "本周额度".to_owned(),
        (QuotaSpan::Weekly, None, Language::Japanese) => "週間の利用枠".to_owned(),
        (QuotaSpan::Weekly, None, Language::English) => "Weekly limit".to_owned(),
        (QuotaSpan::Weekly, Some(model), Language::TraditionalChinese) => {
            format!("本週 {model} 額度")
        }
        (QuotaSpan::Weekly, Some(model), Language::SimplifiedChinese) => {
            format!("本周 {model} 额度")
        }
        (QuotaSpan::Weekly, Some(model), Language::Japanese) => format!("{model} の週間の利用枠"),
        (QuotaSpan::Weekly, Some(model), Language::English) => format!("Weekly {model} limit"),
        (QuotaSpan::Unknown, _, Language::TraditionalChinese) => "額度".to_owned(),
        (QuotaSpan::Unknown, _, Language::SimplifiedChinese) => "额度".to_owned(),
        (QuotaSpan::Unknown, _, Language::Japanese) => "利用枠".to_owned(),
        (QuotaSpan::Unknown, _, Language::English) => "Usage limit".to_owned(),
    }
}

/// `opus` → `Opus`, `sonnet_only` → `Sonnet only`.
fn shown_model(model: &str) -> String {
    capitalized(&model.replace('_', " "))
}

fn capitalized(words: &str) -> String {
    let mut words = words.to_owned();
    if let Some(first) = words.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    words
}

fn uncapitalized(words: &str) -> String {
    let mut words = words.to_owned();
    if let Some(first) = words.get_mut(..1) {
        first.make_ascii_lowercase();
    }
    words
}

/// `14:20` within a day, else with its date.
fn when(at: Timestamp, now: Timestamp, zone: &TimeZone, language: Language) -> String {
    let local = at.to_zoned(zone.clone());
    let time = format!("{:02}:{:02}", local.hour(), local.minute());
    let is_soon = at.duration_since(now) < jiff::SignedDuration::from_hours(20);
    if is_soon {
        return match language {
            Language::English => format!("at {time}"),
            _ => format!("{time} "),
        };
    }
    let (month, day) = (local.month(), local.day());
    match language {
        Language::TraditionalChinese | Language::SimplifiedChinese => {
            format!("{month} 月 {day} 日 {time} ")
        }
        Language::Japanese => format!("{month}月{day}日 {time} "),
        Language::English => format!("on {month}/{day} at {time}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str) -> Timestamp {
        text.parse().unwrap()
    }

    fn until(text: &str) -> AlertEvent {
        AlertEvent::Reached { until: at(text) }
    }

    #[test]
    fn says_which_window_and_when_in_each_language() {
        let zone = TimeZone::get("Asia/Taipei").unwrap();
        let now = at("2026-11-22T04:00:00Z");
        let soon = until("2026-11-22T06:20:00Z");
        assert_eq!(
            fallback("five_hour", soon, "zh-Hant-TW", "MacBook Pro", now, &zone),
            "5 小時額度用完了，14:20 恢復 · MacBook Pro"
        );
        assert_eq!(
            fallback("five_hour", soon, "en", "Studio", now, &zone),
            "5-hour limit reached, back at 14:20 · Studio"
        );
        let later = until("2026-11-26T01:00:00Z");
        let back = AlertEvent::Restored;
        assert_eq!(
            fallback("seven_day_opus", later, "zh-Hans", "", now, &zone),
            "本周 Opus 额度用完了，11 月 26 日 09:00 恢复"
        );
        assert_eq!(
            fallback("seven_day", back, "ja", "Studio", now, &zone),
            "週間の利用枠が回復しました · Studio"
        );
        assert_eq!(
            fallback("seven_day_sonnet_only", back, "zh-TW", "", now, &zone),
            "本週 Sonnet only 額度恢復了，可以繼續使用"
        );
    }

    #[test]
    fn says_of_codexs_that_they_are_its_own() {
        let zone = TimeZone::get("Asia/Taipei").unwrap();
        let now = at("2026-11-22T04:00:00Z");
        let soon = until("2026-11-22T06:20:00Z");
        let said = |window, event, language| fallback(window, event, language, "", now, &zone);
        for (language, words) in [
            ("zh-Hant-TW", "Codex 的 5 小時額度用完了，14:20 恢復"),
            ("zh-Hans", "Codex 的 5 小时额度用完了，14:20 恢复"),
            (
                "ja",
                "Codex の 5 時間の利用枠を使い切りました。14:20 に回復します",
            ),
            ("en", "Codex 5-hour limit reached, back at 14:20"),
        ] {
            assert_eq!(said("codex_five_hour", soon, language), words);
        }
        for (window, language, words) in [
            (
                "codex_weekly",
                "zh-Hans",
                "Codex 的本周额度恢复了，可以继续使用",
            ),
            ("codex_weekly", "en", "Codex weekly limit is back"),
            ("codex_other", "zh-Hans", "Codex 的额度恢复了，可以继续使用"),
        ] {
            assert_eq!(said(window, AlertEvent::Restored, language), words);
        }
    }

    /// Nobody can say when it is over, and none of the person's own windows ran out.
    #[test]
    fn says_of_what_the_company_allows_that_it_is_the_companys() {
        for (language, reached, lifted) in [
            (
                "zh-Hant-TW",
                "Codex：公司或工作區的上限到了 · Studio",
                "Codex：公司或工作區的上限解除了，可以繼續使用 · Studio",
            ),
            (
                "zh-Hans",
                "Codex：公司或工作区的上限到了 · Studio",
                "Codex：公司或工作区的上限解除了，可以继续使用 · Studio",
            ),
            (
                "ja",
                "Codex：上限に達しました（会社またはワークスペース） · Studio",
                "Codex：上限が解除されました（会社またはワークスペース） · Studio",
            ),
            (
                "en",
                "Codex limit reached (company/workspace) · Studio",
                "Codex limit lifted (company/workspace) · Studio",
            ),
        ] {
            let said = |event| {
                let now = Timestamp::UNIX_EPOCH;
                fallback(
                    "codex_workspace",
                    event,
                    language,
                    "Studio",
                    now,
                    &TimeZone::UTC,
                )
            };
            assert_eq!(said(AlertEvent::ReachedUndated), reached);
            assert_eq!(said(AlertEvent::Restored), lifted);
        }
    }
}
