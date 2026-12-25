//! Whether Linux takes the time zone. An account whose Linux goes by another one is not let up.

use cm_daemon::testing::refuse_timezone;
use cm_instance::testing::MockSocks;
use cm_proto::{ErrorCode, InstancePatch, InstanceState, NewInstance, UpdateInstance, method};

use crate::common::{project_dir, share};
use crate::support::{
    choose_timezone, launch, new_account, output, patient, proxy, shell, start, stop, view,
};

/// The start's own try and the first one after it.
const TWICE: u32 = 2;

#[tokio::test]
async fn a_time_zone_chosen_by_an_old_name_is_todays_in_linux() {
    let daemon = launch(patient()).await;
    let client = daemon.client().await;
    let socks = MockSocks::start().await;
    let proxy = proxy(&client, "Anywhere", socks.address()).await;
    let account = client
        .call::<method::InstanceCreate>(NewInstance {
            timezone: Some("Asia/Calcutta".into()),
            ..new_account("Work", Some(proxy))
        })
        .await
        .unwrap()
        .instance;
    let project = project_dir();
    share(&client, project.path(), account.id).await;
    assert_eq!(account.environment.timezone.as_str(), "Asia/Calcutta");
    let mut session = shell(&daemon, account.id, project.path()).await;
    assert_eq!(output(&mut session).await, "Asia/Kolkata en_US.UTF-8\n");

    let account = choose_timezone(&client, account.id, "US/Pacific").await;
    assert_eq!(account.environment.timezone.as_str(), "US/Pacific");
    let mut session = shell(&daemon, account.id, project.path()).await;
    assert_eq!(
        output(&mut session).await,
        "America/Los_Angeles en_US.UTF-8\n"
    );
    daemon.stop().await;
}

#[tokio::test]
async fn a_time_zone_of_no_place_is_refused() {
    let daemon = launch(patient()).await;
    let client = daemon.client().await;
    let named = |timezone: &str| NewInstance {
        timezone: Some(timezone.into()),
        ..new_account("Work", None)
    };
    for name in ["Factory", "Mars/Base"] {
        let refused = client
            .call::<method::InstanceCreate>(named(name))
            .await
            .unwrap_err();
        assert_eq!(refused.code, ErrorCode::InvalidTimezone, "{name}");
        assert_eq!(refused.param("timezone"), Some(name));
    }
    let id = client
        .call::<method::InstanceCreate>(named("Asia/Taipei"))
        .await
        .unwrap()
        .instance
        .id;
    let patch = InstancePatch {
        timezone: Some("Factory".into()),
        ..InstancePatch::default()
    };
    let refused = client
        .call::<method::InstanceUpdate>(UpdateInstance { id, patch })
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::InvalidTimezone);
    let account = view(&client, id).await.instance;
    assert_eq!(account.environment.timezone.as_str(), "Asia/Taipei");
    daemon.stop().await;
}

#[tokio::test]
async fn a_linux_that_takes_the_time_zone_only_later_is_let_up() {
    let daemon = launch(patient()).await;
    let client = daemon.client().await;
    let socks = MockSocks::start().await;
    let proxy = proxy(&client, "Anywhere", socks.address()).await;
    let new = NewInstance {
        timezone: Some("Asia/Taipei".into()),
        ..new_account("Work", Some(proxy))
    };
    let created = client.call::<method::InstanceCreate>(new).await.unwrap();
    let id = created.instance.id;
    refuse_timezone(daemon.paths.data_dir(), id, TWICE).unwrap();
    let status = start(&client, id).await.unwrap();
    assert_eq!(status.state, InstanceState::Running);
    daemon.stop().await;
}

#[tokio::test]
async fn a_linux_that_never_takes_the_time_zone_is_stopped_again() {
    let daemon = launch(patient()).await;
    let client = daemon.client().await;
    let socks = MockSocks::start().await;
    let proxy = proxy(&client, "Anywhere", socks.address()).await;
    let new = NewInstance {
        timezone: Some("Asia/Taipei".into()),
        ..new_account("Work", Some(proxy))
    };
    let created = client.call::<method::InstanceCreate>(new).await.unwrap();
    let account = created.instance;
    let data = daemon.paths.data_dir();
    refuse_timezone(data, account.id, u32::MAX).unwrap();
    let error = start(&client, account.id).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::TimezoneNotSet);
    assert_eq!(error.param("account"), Some(account.command().as_str()));
    let state = view(&client, account.id).await.status.state;
    assert_eq!(state, InstanceState::Failed { error });

    // Nothing of the failed start is in the way of the next one.
    refuse_timezone(data, account.id, 0).unwrap();
    let status = start(&client, account.id).await.unwrap();
    assert_eq!(status.state, InstanceState::Running);
    assert_eq!(
        stop(&client, account.id).await.state,
        InstanceState::Stopped
    );
    daemon.stop().await;
}
