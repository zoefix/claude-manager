//! The usage of an account that has Claude and Codex, against an in-process daemon with the
//! simulated runtime: a limit of either is told and over on its own, and of many accounts only the
//! one that somebody looks at has its Codex asked.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use std::time::Duration;

use cm_client::EventStream;
use cm_daemon::testing::{self, CodexPerson, GuestCodex};
use cm_model::Provider;
use cm_proto::{CodexWindowKind, DeskNotice, DeskNoticeBody, Event, method};
use common::codex::{
    Work, create, minutes_until, signed_in, start, stop, target, times_asked, until,
};
use common::{eventually, next_event};

const ZOE: &str = "zoe@example.com";
const LIMITS: &str = "account/rateLimits/read";
/// What both call their short window.
const FIVE_HOURS: &str = "five_hour";

/// Whose limit is told, and whether it is over.
type Limit = (Provider, bool);

/// What the notice window told of limits since somebody listens, each notice once.
struct Told {
    events: EventStream,
    seen: Vec<String>,
    limits: Vec<Limit>,
}

impl Told {
    async fn by(work: &Work) -> Self {
        Self {
            events: work.window.subscribe(None).await.unwrap(),
            seen: Vec::new(),
            limits: Vec::new(),
        }
    }

    fn take(&mut self, notices: Vec<DeskNotice>) {
        for notice in notices {
            if self.seen.contains(&notice.id) {
                continue;
            }
            self.seen.push(notice.id);
            let (provider, window, is_over) = match notice.body {
                DeskNoticeBody::QuotaReached {
                    provider, window, ..
                } => (provider, window, false),
                DeskNoticeBody::QuotaRestored {
                    provider, window, ..
                } => (provider, window, true),
                _ => continue,
            };
            assert_eq!(window, FIVE_HOURS);
            let whose = provider.expect("an account with both names either");
            self.limits.push((whose, is_over));
        }
    }

    /// Waits for one more, which has to be this one.
    async fn next(&mut self, expected: Limit) {
        let before = self.limits.len();
        while self.limits.len() == before {
            let is_list = |event: &Event| matches!(event, Event::DeskNoticesChanged(_));
            let Event::DeskNoticesChanged(list) = next_event(&mut self.events, is_list).await
            else {
                unreachable!();
            };
            self.take(list.notices);
        }
        assert_eq!(self.limits[before..], [expected]);
    }
}

/// So much of the five hours of its Claude is used.
async fn claude_used(work: &Work, percent: f64) {
    let limits = [(FIVE_HOURS, percent, Some("2030-01-01T00:00:00Z"))];
    let data = work.daemon.paths.data_dir();
    let heard = testing::report_usage(data, work.id, &limits).await;
    heard.expect("the daemon runs");
}

/// The same of its Codex, which is asked at once.
async fn codex_used(work: &Work, percent: u8) {
    work.guest().set_used(percent);
    work.ask::<method::CodexRefresh>().await.unwrap();
}

#[tokio::test]
async fn a_limit_of_either_is_told_and_over_on_its_own() {
    let work = Work::signed_in(ZOE).await;
    let mut told = Told::by(&work).await;
    claude_used(&work, 100.0).await;
    told.next((Provider::Claude, false)).await;
    codex_used(&work, 100).await;
    told.next((Provider::Codex, false)).await;

    // Only one of them is read again: the other stands as it was.
    codex_used(&work, 100).await;
    claude_used(&work, 3.0).await;
    told.next((Provider::Claude, true)).await;
    claude_used(&work, 4.0).await;
    codex_used(&work, 5).await;
    told.next((Provider::Codex, true)).await;

    tokio::time::sleep(Duration::from_millis(300)).await;
    let list = work.window.call::<method::DeskNoticeList>(()).await;
    told.take(list.unwrap().notices);
    assert_eq!(told.limits.len(), 4, "{:?}", told.limits);
    work.daemon.stop().await;
}

/// Nothing got room again: the limit went with its Claude.
#[tokio::test]
async fn one_that_goes_with_its_claude_is_not_said_to_be_over() {
    let work = Work::signed_in(ZOE).await;
    let mut told = Told::by(&work).await;
    claude_used(&work, 100.0).await;
    told.next((Provider::Claude, false)).await;
    work.remove(Provider::Claude, false).await.unwrap();
    // Every limit is looked at again whenever one of the two is read.
    codex_used(&work, 5).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    let list = work.window.call::<method::DeskNoticeList>(()).await;
    told.take(list.unwrap().notices);
    assert_eq!(told.limits, [(Provider::Claude, false)]);
    let shown = work.ask::<method::InstanceQuotaGet>().await.unwrap();
    assert!(shown.five_hour.is_none() && shown.codex.is_some());
    work.daemon.stop().await;
}

/// What is shown is what was read last: every account's is on the screen at once, and each Codex
/// that is asked keeps its service up.
#[tokio::test]
async fn of_ten_accounts_only_the_one_somebody_looks_at_is_asked() {
    let work = Work::signed_in(ZOE).await;
    let window = &work.window;
    let mut ids = vec![work.id];
    for n in 2..=10 {
        ids.push(create(window, &format!("Work {n}"), true).await);
    }
    let guest = |id| testing::guest_codex(work.daemon.paths.data_dir(), id).unwrap();
    let guests: Vec<GuestCodex> = ids.iter().map(|id| guest(*id)).collect();
    for (id, guest) in ids.iter().zip(&guests).skip(1) {
        guest.set_person(CodexPerson::SignedIn(ZOE.into()));
        start(window, *id).await;
        until(window, *id, |codex| codex.sign_in == signed_in(ZOE)).await;
    }
    let quota = async |id| {
        let read = window.call::<method::InstanceQuotaGet>(target(id)).await;
        read.unwrap().codex
    };
    // Read as they started, and then nobody needs them.
    for id in &ids {
        eventually(|| async { quota(*id).await.is_some() }).await;
    }
    minutes_until(|| guests.iter().all(|guest| !guest.is_up())).await;
    for guest in &guests {
        guest.take_asked();
    }

    for _ in 0..3 {
        for id in &ids {
            assert_eq!(quota(*id).await.unwrap().windows.len(), 2);
        }
    }
    tokio::time::sleep(Duration::from_millis(200)).await;
    for guest in &guests {
        assert!(!guest.is_up() && guest.take_asked().is_empty());
    }

    let front = 4;
    guests[front].set_used(71);
    let looked = window.call::<method::CodexRefresh>(target(ids[front]));
    assert_eq!(looked.await.unwrap().sign_in, signed_in(ZOE));
    let shown = quota(ids[front]).await.unwrap().windows[0];
    assert_eq!((shown.kind, shown.percent), (CodexWindowKind::FiveHour, 71));
    tokio::time::sleep(Duration::from_millis(200)).await;
    for (at, guest) in guests.iter().enumerate() {
        let is_asked = times_asked(guest, LIMITS) > 0;
        assert_eq!(
            (guest.is_up(), is_asked),
            (at == front, at == front),
            "{at}"
        );
    }

    // With Linux off, what was read last is still there, and nothing starts it.
    stop(window, ids[front]).await;
    assert_eq!(quota(ids[front]).await.unwrap().windows[0].percent, 71);
    assert!(!guests[front].is_up());
    work.daemon.stop().await;
}
