//! The accounts overview through a real session: what it serves, its stream at most once a second
//! and only while watched, stopping an account behind its own switch, and the notifications of
//! a usage limit.

use std::sync::Arc;
use std::time::Duration;

use cm_chat_proto::{Provider, Timestamp};
use cm_proto::{RemoteAction, RemoteOutcome};
use cm_remote::api::{AccountState, ApiError, PhoneCapability};
use cm_remote::{PushKeyRing, PushMessageKind};
use serde_json::{Value, json};

use super::api::{Api, connected_with};
use crate::remote::accounts::{AlertEvent, QuotaAlert};
use crate::remote::push::send::{PushKind, QUOTA_TTL};
use crate::remote::testing::accounts::FakeAccounts;
use crate::remote::testing::chats::account;

async fn watching() -> (Api, Arc<FakeAccounts>) {
    let accounts = Arc::new(FakeAccounts::default());
    let mut api =
        connected_with(Arc::clone(&accounts) as Arc<dyn crate::remote::accounts::Accounts>).await;
    api.call(
        "push.setPrefs",
        json!({"language": "zh-Hant-TW", "isDetailed": true,
               "kinds": ["needsYou", "quotaReached", "quotaRestored"]}),
    )
    .await
    .unwrap();
    (api, accounts)
}

fn seen(conversations: u32, sessions: u32) -> Value {
    json!({"account": account(), "seen": {"conversations": conversations, "sessions": sessions}})
}

/// The events the phone gets within `wait`, with their subscription.
async fn events_within(api: &mut Api, wait: Duration) -> Vec<(u64, Value)> {
    let mut events = Vec::new();
    let until = tokio::time::Instant::now() + wait;
    loop {
        let left = until.saturating_duration_since(tokio::time::Instant::now());
        if left.is_zero() {
            return events;
        }
        match tokio::time::timeout(left, api.next_event()).await {
            Ok(event) => events.push(event),
            Err(_) => return events,
        }
    }
}

#[tokio::test(start_paused = true)]
async fn the_overview_and_a_detail_are_read_for_the_request_in_the_phones_language() {
    let (mut api, accounts) = watching().await;
    let overview = api.call("accounts.overview", json!({})).await.unwrap();
    assert_eq!(overview["accounts"][0]["name"], "Work");
    assert_eq!(overview["accounts"][0]["work"]["conversations"], 2);
    assert_eq!(overview["computer"]["name"], "Studio");
    let detail = api
        .call("account.detail", json!({"account": account()}))
        .await
        .unwrap();
    assert_eq!(detail["account"]["id"], account().to_string());
    assert_eq!((accounts.overviews(), accounts.details()), (1, 1));
    assert_eq!(accounts.languages(), ["zh-Hant-TW"]);
    let refused = api
        .call(
            "account.detail",
            json!({"account": account(), "resources": true}),
        )
        .await;
    assert!(
        matches!(refused, Err(ApiError::Invalid { .. })),
        "{refused:?}"
    );
}

#[tokio::test(start_paused = true)]
async fn the_stream_says_what_changed_at_most_once_a_second_and_only_while_watched() {
    let (mut api, accounts) = watching().await;
    accounts.change(|account| account.run.state = AccountState::Stopping);
    assert!(
        events_within(&mut api, Duration::from_secs(3))
            .await
            .is_empty(),
        "nothing goes to a phone that does not watch"
    );
    let watching = api.call("accounts.watch", json!({})).await.unwrap();
    let stream = watching["subscription"].as_u64().unwrap();
    let read_before = accounts.overviews();
    for _ in 0..5 {
        accounts.change(|account| {
            if let Some(work) = &mut account.work {
                work.working += 1;
            }
        });
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let events = events_within(&mut api, Duration::from_millis(1500)).await;
    let changed: Vec<&Value> = events
        .iter()
        .filter(|(subscription, _)| *subscription == stream)
        .map(|(_, body)| body)
        .collect();
    // The first reading after `accounts.watch` goes out whole: the computer, then the account.
    assert_eq!(
        changed.len(),
        2,
        "five changes within a second go as one reading: {changed:?}"
    );
    assert_eq!(changed[0]["kind"], "computer");
    assert_eq!(changed[1]["kind"], "changed");
    assert_eq!(changed[1]["account"]["work"]["working"], 6);
    assert_eq!(
        accounts.overviews() - read_before,
        1,
        "the overview is read once for the changes"
    );
    accounts.stir();
    assert!(
        events_within(&mut api, Duration::from_secs(2))
            .await
            .is_empty(),
        "what did not change is not sent"
    );
    api.call("accounts.unwatch", json!({})).await.unwrap();
    let read_after = accounts.overviews();
    accounts.change(|account| account.name = "Renamed".to_owned());
    assert!(
        events_within(&mut api, Duration::from_secs(3))
            .await
            .is_empty()
    );
    assert_eq!(
        accounts.overviews(),
        read_after,
        "nobody watches, nothing is read"
    );
}

#[tokio::test(start_paused = true)]
async fn stopping_needs_its_own_switch_and_the_numbers_the_phone_saw() {
    let (mut api, accounts) = watching().await;
    assert_eq!(
        api.call("account.stop", seen(2, 5)).await,
        Err(ApiError::NotAllowed {
            capability: PhoneCapability::StartStop
        })
    );
    assert!(
        accounts.stops().is_empty(),
        "the computer never heard of it"
    );
    api.start_stop(true).await;
    let changed = api.call("account.stop", seen(0, 0)).await.unwrap();
    assert_eq!(changed["kind"], "changed");
    assert_eq!(changed["work"]["conversations"], 2);
    let stopping = api.call("account.stop", seen(2, 5)).await.unwrap();
    assert_eq!(stopping["kind"], "stopping");
    assert_eq!(stopping["account"]["run"]["state"]["kind"], "stopping");
    let outcomes: Vec<RemoteOutcome> = api
        .activity()
        .await
        .into_iter()
        .filter(|done| done.action == RemoteAction::StopAccount)
        .map(|done| done.outcome)
        .collect();
    assert_eq!(
        outcomes,
        [
            RemoteOutcome::Succeeded,
            RemoteOutcome::Refused,
            RemoteOutcome::Refused
        ],
        "newest first: the stop, the numbers that changed, the missing switch"
    );
    api.start_stop(false).await;
    assert_eq!(
        api.call("account.stop", seen(2, 5)).await,
        Err(ApiError::NotAllowed {
            capability: PhoneCapability::StartStop
        }),
        "a switch turned off holds for the next request at once"
    );
    assert_eq!(accounts.stops().len(), 2);
}

#[tokio::test(start_paused = true)]
async fn a_replayed_stop_does_nothing_more_once_the_switch_is_gone() {
    let (mut api, accounts) = watching().await;
    api.start_stop(true).await;
    api.call("account.stop", seen(2, 5)).await.unwrap();
    api.start_stop(false).await;
    for _ in 0..3 {
        assert!(api.call("account.stop", seen(2, 5)).await.is_err());
    }
    assert_eq!(accounts.stops().len(), 1);
}

/// The answer lost on the way, the phone sends the same stop again: the first answer, and the
/// account is not stopped twice (by then the numbers differ, and a new stop would say so).
#[tokio::test(start_paused = true)]
async fn a_stop_sent_again_with_its_key_gets_the_first_answer() {
    let (mut api, accounts) = watching().await;
    api.start_stop(true).await;
    let keyed = |key: &str| {
        let mut stop = seen(2, 5);
        stop["key"] = json!(key);
        stop
    };
    let first = api.call("account.stop", keyed("stop-1")).await.unwrap();
    assert_eq!(first["kind"], "stopping");
    accounts.change(|account| account.work = None);
    let again = api.call("account.stop", keyed("stop-1")).await.unwrap();
    assert_eq!(again, first, "the first answer back");
    assert_eq!(accounts.stops().len(), 1, "stopped once");
    let other = api.call("account.stop", keyed("stop-2")).await.unwrap();
    assert_eq!(other["kind"], "changed", "another key is another stop");
    let unkeyed = api.call("account.stop", seen(2, 5)).await.unwrap();
    assert_eq!(unkeyed["kind"], "changed", "without a key, as before");
    assert_eq!(accounts.stops().len(), 3);
    let recorded = api
        .activity()
        .await
        .into_iter()
        .filter(|done| done.action == RemoteAction::StopAccount)
        .count();
    assert_eq!(recorded, 3, "the resend is not recorded again");
    assert_eq!(
        api.call("account.stop", keyed("not a key")).await,
        Err(ApiError::Invalid {
            field: "key".to_owned()
        })
    );
}

fn alert(event: AlertEvent) -> QuotaAlert {
    QuotaAlert {
        account: cm_model::InstanceId::from(account().as_uuid()),
        name: "Work".to_owned(),
        kind: "five_hour".to_owned(),
        event,
    }
}

#[tokio::test(start_paused = true)]
async fn a_reached_limit_and_its_end_reach_the_phone_that_asked_for_them() {
    let (mut api, accounts) = watching().await;
    let until = "2026-11-22T06:20:00Z".parse().unwrap();
    accounts.alert(alert(AlertEvent::Reached { until }));
    api.idle(Duration::from_millis(200)).await;
    let pushes = api.harness.server.pushes();
    assert_eq!(pushes.len(), 1);
    assert_eq!(pushes[0].kind, PushKind::Alert);
    assert_eq!(pushes[0].ttl_seconds, QUOTA_TTL);
    let key = api.phone.push_key.clone().unwrap();
    let message = PushKeyRing::new(key.clone())
        .open_message(&pushes[0].payload)
        .unwrap();
    assert_eq!(message.kind, PushMessageKind::QuotaReached);
    assert_eq!(message.title.text, "Work");
    let quota = message.quota.clone().unwrap();
    assert_eq!(quota.window, "five_hour");
    assert_eq!(
        quota.until_millis,
        u64::try_from(until.as_millisecond()).ok()
    );
    assert!(
        message.fallback.starts_with("5 小時額度用完了"),
        "{}",
        message.fallback
    );
    accounts.alert(alert(AlertEvent::Restored));
    api.idle(Duration::from_millis(200)).await;
    let pushes = api.harness.server.pushes();
    assert_eq!(pushes.len(), 2);
    let back = PushKeyRing::new(key)
        .open_message(&pushes[1].payload)
        .unwrap();
    assert_eq!(back.kind, PushMessageKind::QuotaRestored);
    assert_eq!(
        back.collapse_id, message.collapse_id,
        "the end replaces the limit"
    );
}

fn alert_of(window: &str, event: AlertEvent) -> QuotaAlert {
    QuotaAlert {
        kind: window.to_owned(),
        ..alert(event)
    }
}

/// Its app would take them for Claude's.
#[tokio::test(start_paused = true)]
async fn a_phone_from_before_codex_hears_nothing_of_its_limits() {
    let (mut api, accounts) = watching().await;
    let until = "2026-11-22T06:20:00Z".parse().unwrap();
    for (window, event) in [
        ("codex_five_hour", AlertEvent::Reached { until }),
        ("codex_five_hour", AlertEvent::Restored),
        ("codex_workspace", AlertEvent::ReachedUndated),
        ("codex_workspace", AlertEvent::Restored),
    ] {
        accounts.alert(alert_of(window, event));
    }
    api.idle(Duration::from_millis(200)).await;
    assert!(api.harness.server.pushes().is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_phone_that_knows_codex_is_told_whose_limit_it_is() {
    use PushMessageKind::{QuotaReached, QuotaRestored};
    let (mut api, accounts) = watching().await;
    api.notes.set_features(api.id, vec!["codex".to_owned()]);
    api.call(
        "push.setPrefs",
        json!({"language": "zh-Hans", "isDetailed": false,
               "kinds": ["quotaReached", "quotaRestored"]}),
    )
    .await
    .unwrap();
    let mut keys = PushKeyRing::new(api.phone.push_key.clone().unwrap());
    let until: Timestamp = "2026-11-22T06:20:00Z".parse().unwrap();
    let reached = AlertEvent::Reached { until };
    let mut tags = Vec::new();
    for (window, event, provider, kind, words) in [
        (
            "codex_weekly",
            reached,
            Provider::Codex,
            QuotaReached,
            "Codex 的本周额度用完了",
        ),
        (
            "seven_day",
            reached,
            Provider::Claude,
            QuotaReached,
            "本周额度用完了",
        ),
        (
            "codex_workspace",
            AlertEvent::ReachedUndated,
            Provider::Codex,
            QuotaReached,
            "Codex：公司或工作区的上限到了 · ",
        ),
        (
            "codex_workspace",
            AlertEvent::Restored,
            Provider::Codex,
            QuotaRestored,
            "Codex：公司或工作区的上限解除了，可以继续使用 · ",
        ),
    ] {
        accounts.alert(alert_of(window, event));
        api.idle(Duration::from_millis(200)).await;
        let pushes = api.harness.server.pushes();
        assert_eq!(pushes.len(), tags.len() + 1, "{window}");
        let message = keys.open_message(&pushes.last().unwrap().payload).unwrap();
        assert_eq!(
            (message.provider, message.kind),
            (provider, kind),
            "{window}"
        );
        assert!(message.fallback.starts_with(words), "{}", message.fallback);
        let quota = message.quota.unwrap();
        let millis = |until: Timestamp| u64::try_from(until.as_millisecond()).unwrap();
        assert_eq!(quota.window, window);
        assert_eq!(quota.until_millis, event.until().map(millis));
        tags.push(message.collapse_id);
    }
    assert_ne!(tags[0], tags[1], "neither replaces the other's");
    assert_eq!(tags[2], tags[3], "the end replaces the limit");
}

#[tokio::test(start_paused = true)]
async fn a_phone_that_did_not_ask_for_limits_hears_none() {
    let (mut api, accounts) = watching().await;
    api.call(
        "push.setPrefs",
        json!({"language": "en", "isDetailed": true, "kinds": ["needsYou", "quotaRestored"]}),
    )
    .await
    .unwrap();
    accounts.alert(alert(AlertEvent::Reached {
        until: "2026-11-22T06:20:00Z".parse().unwrap(),
    }));
    api.idle(Duration::from_millis(200)).await;
    assert!(api.harness.server.pushes().is_empty());
    accounts.alert(alert(AlertEvent::Restored));
    api.idle(Duration::from_millis(200)).await;
    assert_eq!(api.harness.server.pushes().len(), 1);
}
