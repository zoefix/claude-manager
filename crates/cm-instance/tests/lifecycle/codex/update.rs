//! A new release of Codex: an earlier one goes on being used until it is there and nobody needs
//! the other any more, whatever keeps it from coming.

use std::time::Duration;

use cm_instance::testing::{CODEX_VERSION, CodexService, EARLIER_CODEX_VERSION, GuestOs};
use cm_instance::{CodexInstall, InstanceEvent, InstanceState, StopCause};
use tokio::time::Instant;

use super::{
    LONG, SOON, history, holds, in_linux, install_state, installs, reaches, restart, scripts, seen,
    with_codex,
};
use crate::fixture::Fixture;

/// How often a service that somebody needs is looked at again.
const MINUTE: Duration = Duration::from_secs(60);

/// What goes wrong in the Linux.
type Trouble = fn(&mut GuestOs);

/// An account whose Codex came with an earlier version of the app.
async fn updated(prepare: impl FnOnce(&mut GuestOs)) -> Fixture {
    let fixture = with_codex(|os| {
        os.provisioned = true;
        os.codex.installed = Some(EARLIER_CODEX_VERSION.into());
        prepare(os);
    });
    fixture.ready().await
}

fn ready_with(version: &str) -> CodexInstall {
    CodexInstall::Ready {
        version: version.into(),
    }
}

async fn is_in_use(fixture: &Fixture, version: &str) {
    let wanted = ready_with(version);
    reaches(fixture, |install| *install == wanted).await;
}

/// The release that the service which runs is of.
fn served(fixture: &Fixture) -> Option<String> {
    in_linux(fixture, |codex| {
        codex
            .service
            .as_ref()
            .map(|service| service.version.clone())
    })
}

#[tokio::test(start_paused = true)]
async fn an_earlier_release_is_used_at_once_and_makes_way_once_the_new_one_is_there() {
    let fixture = with_codex(|os| {
        os.provisioned = true;
        os.codex.installed = Some(EARLIER_CODEX_VERSION.into());
        os.codex.install_time = 10 * MINUTE;
    });
    let history = history(&fixture);
    let fixture = fixture.ready().await;
    let asked = Instant::now();
    fixture.runtime.codex_ready().await.unwrap();
    assert!(asked.elapsed() < SOON, "{:?}", asked.elapsed());
    assert_eq!(served(&fixture).unwrap(), EARLIER_CODEX_VERSION);

    // Another conversation opens, and the service rests, while the new one still comes in.
    tokio::time::sleep(MINUTE).await;
    assert_eq!((installs(&fixture), holds(&fixture)), (1, 0));
    let asked = Instant::now();
    fixture.runtime.codex_ready().await.unwrap();
    assert!(fixture.runtime.rest_codex().await.unwrap());
    fixture.runtime.codex_ready().await.unwrap();
    assert!(asked.elapsed() < SOON, "{:?}", asked.elapsed());

    is_in_use(&fixture, CODEX_VERSION).await;
    assert_eq!(served(&fixture).unwrap(), CODEX_VERSION);
    assert_eq!((installs(&fixture), holds(&fixture)), (1, 0));
    // Nobody is told of an installation that nobody waits for.
    let states: Vec<_> = seen(&history).await.into_iter().map(|it| it.1).collect();
    let expected = [
        CodexInstall::Waiting,
        ready_with(EARLIER_CODEX_VERSION),
        ready_with(CODEX_VERSION),
    ];
    assert_eq!(states, expected);
}

#[tokio::test(start_paused = true)]
async fn a_turn_under_way_and_a_terminal_keep_the_earlier_release() {
    let fixture = updated(|os| {
        os.codex.install_time = MINUTE;
        os.codex.busy_renewals = 2;
    })
    .await;
    fixture.runtime.codex_ready().await.unwrap();
    in_linux(&fixture, |codex| codex.is_in_a_terminal = true);
    tokio::time::sleep(LONG).await;
    assert_eq!(served(&fixture).unwrap(), EARLIER_CODEX_VERSION);
    assert_eq!(install_state(&fixture), ready_with(EARLIER_CODEX_VERSION));
    assert_eq!((installs(&fixture), holds(&fixture)), (1, 0));

    in_linux(&fixture, |codex| codex.is_in_a_terminal = false);
    tokio::time::sleep(2 * MINUTE).await;
    assert_eq!(served(&fixture).unwrap(), EARLIER_CODEX_VERSION);
    tokio::time::sleep(MINUTE + SOON).await;
    assert_eq!(served(&fixture).unwrap(), CODEX_VERSION);
    assert_eq!(install_state(&fixture), ready_with(CODEX_VERSION));
}

/// Neither a conversation nor Linux waits for the new one, and nobody is bothered with it.
#[tokio::test(start_paused = true)]
async fn when_the_new_release_cannot_come_the_earlier_one_goes_on() {
    let troubles: [fn(&mut GuestOs); 2] = [
        |os| os.codex.install_failures = u32::MAX,
        |os| os.codex.is_disk_full = true,
    ];
    for trouble in troubles {
        let mut fixture = updated(trouble).await;
        for _ in 0..3 {
            fixture.runtime.codex_ready().await.unwrap();
            assert_eq!(install_state(&fixture), ready_with(EARLIER_CODEX_VERSION));
            tokio::time::sleep(10 * MINUTE).await;
        }
        assert_eq!(holds(&fixture), 0);
        let is_about_codex = |event: &InstanceEvent| match event {
            InstanceEvent::Warning(said) => said.contains("Codex"),
            _ => false,
        };
        assert!(!fixture.drain_events().iter().any(is_about_codex));

        in_linux(&fixture, |codex| {
            codex.install_failures = 0;
            codex.is_disk_full = false;
        });
        tokio::time::sleep(LONG).await;
        assert_eq!(served(&fixture).unwrap(), CODEX_VERSION);
    }
}

/// Neither the tries of every hour nor a download without an end count as somebody's work.
#[tokio::test(start_paused = true)]
async fn linux_stops_for_being_idle_with_an_update_under_way() {
    let troubles: [(Trouble, usize); 2] = [
        (|os| os.codex.install_failures = u32::MAX, 12),
        (|os| os.codex.install_time = 10 * LONG, 1),
    ];
    let limit = 3 * LONG;
    for (trouble, tries) in troubles {
        let fixture = updated(trouble).await;
        fixture.runtime.set_idle_limit(Some(limit));
        let began = Instant::now();
        let stopped = InstanceState::Stopped(StopCause::Idle);
        fixture
            .wait_for_within(2 * limit, |state| *state == stopped)
            .await;
        assert!(began.elapsed() < limit + MINUTE, "{:?}", began.elapsed());
        assert!(installs(&fixture) >= tries, "{}", installs(&fixture));
    }
}

#[tokio::test(start_paused = true)]
async fn an_update_that_linux_stops_under_goes_on_at_the_next_boot() {
    let fixture = updated(|os| os.codex.install_time = LONG).await;
    fixture.runtime.codex_ready().await.unwrap();
    tokio::time::sleep(MINUTE).await;
    in_linux(&fixture, |codex| codex.install_time = Duration::ZERO);
    restart(&fixture).await;
    fixture.runtime.codex_ready().await.unwrap();
    is_in_use(&fixture, CODEX_VERSION).await;
    assert_eq!(installs(&fixture), 2);
    assert_eq!(served(&fixture).unwrap(), CODEX_VERSION);
}

/// It came in, and Linux stopped before nobody needed the other any more.
#[tokio::test(start_paused = true)]
async fn what_waits_since_the_last_boot_is_in_use_before_anybody_is_sent_to_it() {
    let fixture = updated(|os| {
        os.codex.waiting = Some(CODEX_VERSION.into());
    })
    .await;
    fixture.runtime.codex_ready().await.unwrap();
    assert_eq!(served(&fixture).unwrap(), CODEX_VERSION);
    assert_eq!(install_state(&fixture), ready_with(CODEX_VERSION));
    tokio::time::sleep(LONG).await;
    assert_eq!(scripts(&fixture), "files renew start");
}

#[tokio::test(start_paused = true)]
async fn a_new_release_that_does_not_start_is_not_tried_again_before_the_next_boot() {
    let fixture = updated(|os| os.codex.is_broken = true).await;
    fixture.runtime.codex_ready().await.unwrap();
    tokio::time::sleep(LONG).await;
    assert_eq!(served(&fixture).unwrap(), EARLIER_CODEX_VERSION);
    assert_eq!(install_state(&fixture), ready_with(EARLIER_CODEX_VERSION));
    let before = scripts(&fixture);
    tokio::time::sleep(LONG).await;
    assert_eq!(scripts(&fixture), before);

    in_linux(&fixture, |codex| codex.is_broken = false);
    restart(&fixture).await;
    is_in_use(&fixture, CODEX_VERSION).await;
    assert_eq!(installs(&fixture), 1);
}

/// It did start once, or another server listened then.
#[tokio::test(start_paused = true)]
async fn one_that_stops_starting_makes_way_for_the_one_before() {
    let fixture = updated(|_| {}).await;
    is_in_use(&fixture, CODEX_VERSION).await;
    in_linux(&fixture, |codex| codex.is_broken = true);
    fixture.runtime.codex_ready().await.unwrap();
    assert_eq!(served(&fixture).unwrap(), EARLIER_CODEX_VERSION);
    is_in_use(&fixture, EARLIER_CODEX_VERSION).await;
    tokio::time::sleep(LONG).await;
    assert_eq!(served(&fixture).unwrap(), EARLIER_CODEX_VERSION);
}

/// `codex` in a terminal found that out, of which nobody tells the app.
#[tokio::test(start_paused = true)]
async fn that_the_new_one_made_way_is_known_once_the_app_needs_the_service() {
    let fixture = updated(|_| {}).await;
    is_in_use(&fixture, CODEX_VERSION).await;
    in_linux(&fixture, |codex| {
        codex.is_broken = true;
        codex.waiting = codex.installed.replace(EARLIER_CODEX_VERSION.into());
        codex.service = Some(CodexService {
            version: EARLIER_CODEX_VERSION.into(),
            locale: "C.UTF-8".into(),
        });
    });
    fixture.runtime.codex_ready().await.unwrap();
    is_in_use(&fixture, EARLIER_CODEX_VERSION).await;
    assert_eq!(served(&fixture).unwrap(), EARLIER_CODEX_VERSION);
}

#[tokio::test(start_paused = true)]
async fn taking_codex_out_ends_an_update_under_way() {
    let fixture = updated(|os| os.codex.install_time = LONG).await;
    tokio::time::sleep(MINUTE).await;
    assert_eq!(installs(&fixture), 1);
    fixture.runtime.remove_codex(false).await.unwrap();
    tokio::time::sleep(2 * LONG).await;
    in_linux(&fixture, |codex| {
        assert_eq!((&codex.installed, &codex.waiting), (&None, &None));
    });
    assert!(scripts(&fixture).ends_with("install stop remove"));
}

/// What the app does not work with cannot be used meanwhile either.
#[tokio::test(start_paused = true)]
async fn a_release_the_app_does_not_work_with_is_not_used() {
    for version in ["0.1.0", "99.0.0"] {
        let fixture = with_codex(|os| {
            os.provisioned = true;
            os.codex.installed = Some(version.into());
            os.codex.install_time = MINUTE;
        });
        let fixture = fixture.ready().await;
        fixture.runtime.codex_ready().await.unwrap();
        let service = CodexService {
            version: CODEX_VERSION.into(),
            locale: "C.UTF-8".into(),
        };
        in_linux(&fixture, |codex| assert_eq!(codex.service, Some(service)));
        assert_eq!(install_state(&fixture), ready_with(CODEX_VERSION));
    }
}
