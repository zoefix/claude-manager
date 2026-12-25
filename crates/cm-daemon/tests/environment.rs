#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use std::time::Duration;

use cm_proto::method;
use cm_proto::{
    ErrorCode, InstancePatch, InstanceState, InstanceTarget, NewInstance, ProxyLocationChange,
    ResourcesPatch, StartInstance, UpdateInstance,
};
use common::{TestDaemon, create_instance, fast_timing, ready_instance};

#[tokio::test]
async fn an_account_created_without_a_time_zone_does_not_get_this_computers() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let created = client
        .call::<method::InstanceCreate>(NewInstance {
            name: "Nowhere yet".into(),
            proxy_id: None,
            color: None,
            timezone: None,
            locale: None,
            follow_proxy_region: None,
            resources: ResourcesPatch::default(),
            share_sessions: false,
            sync_host_sessions: true,
            claude_version: None,
            has_claude: true,
            has_codex: false,
        })
        .await
        .unwrap()
        .instance;
    assert_eq!(created.environment.timezone.as_str(), "UTC");
    assert_eq!(created.follow_proxy_region, Some(true));
    assert!(!created.is_timezone_settled, "nothing opens in it yet");
}

#[tokio::test]
async fn environment_and_ip_correction_persist_across_daemon_restart_and_auto_clear() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let id = create_instance(&client, "Settings", None).await.instance.id;
    let correction = serde_json::from_value(serde_json::json!({
        "exitIp":"198.51.100.138","country":"United States","countryCode":"US",
        "region":"Illinois","city":"Chicago","timezone":"America/Chicago"
    }))
    .unwrap();
    let configured = client
        .call::<method::InstanceUpdate>(UpdateInstance {
            id,
            patch: InstancePatch {
                timezone: Some("America/Chicago".into()),
                locale: Some("en_US.UTF-8".into()),
                proxy_location_override: Some(ProxyLocationChange::Set(correction)),
                ..InstancePatch::default()
            },
        })
        .await
        .unwrap()
        .instance;
    assert_eq!(configured.environment.timezone.as_str(), "America/Chicago");
    let unrelated = client
        .call::<method::InstanceUpdate>(UpdateInstance {
            id,
            patch: InstancePatch {
                sort_order: Some(7),
                ..InstancePatch::default()
            },
        })
        .await
        .unwrap()
        .instance;
    assert_eq!(
        unrelated.proxy_location_override,
        configured.proxy_location_override
    );
    let persisted = client
        .call::<method::InstanceGet>(InstanceTarget {
            instance: id.to_string(),
        })
        .await
        .unwrap()
        .instance;
    let directory = daemon.stop().await;
    let daemon = TestDaemon::start_in(directory, fast_timing()).await;
    let client = daemon.client().await;
    let saved = client
        .call::<method::InstanceGet>(InstanceTarget {
            instance: id.to_string(),
        })
        .await
        .unwrap()
        .instance;
    assert_eq!(saved, persisted);
    let automatic = client
        .call::<method::InstanceUpdate>(UpdateInstance {
            id,
            patch: InstancePatch {
                proxy_location_override: Some(ProxyLocationChange::Auto),
                ..InstancePatch::default()
            },
        })
        .await
        .unwrap()
        .instance;
    assert!(automatic.proxy_location_override.is_none());
    assert_eq!(automatic.environment, configured.environment);
    daemon.stop().await;
}

#[tokio::test]
async fn invalid_timezones_and_locales_leave_saved_settings_unchanged() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let id = create_instance(&client, "Validation", None)
        .await
        .instance
        .id;
    let before = client
        .call::<method::InstanceGet>(InstanceTarget {
            instance: id.to_string(),
        })
        .await
        .unwrap()
        .instance;
    for patch in [
        InstancePatch {
            timezone: Some("Mars/Olympus".into()),
            ..InstancePatch::default()
        },
        InstancePatch {
            locale: Some("not a locale".into()),
            ..InstancePatch::default()
        },
    ] {
        assert!(
            client
                .call::<method::InstanceUpdate>(UpdateInstance {
                    id: before.id,
                    patch
                })
                .await
                .is_err()
        );
        let after = client
            .call::<method::InstanceGet>(InstanceTarget {
                instance: before.id.to_string(),
            })
            .await
            .unwrap()
            .instance;
        assert_eq!(after, before);
    }
    daemon.stop().await;
}

#[tokio::test]
async fn the_environment_waits_while_the_account_starts_but_other_settings_do_not() {
    let timing = cm_daemon::Timing {
        fake_step: Duration::from_millis(400),
        ..fast_timing()
    };
    let daemon = TestDaemon::start_with_timing(timing).await;
    let client = daemon.client().await;
    let id = ready_instance(&client, "Starting").await.instance.id;
    let started = client
        .call::<method::InstanceStart>(StartInstance {
            instance: id.to_string(),
            wait: false,
        })
        .await
        .unwrap();
    assert!(matches!(started.state, InstanceState::Starting { .. }));

    let error = client
        .call::<method::InstanceUpdate>(UpdateInstance {
            id,
            patch: InstancePatch {
                timezone: Some("America/Chicago".into()),
                ..InstancePatch::default()
            },
        })
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::Busy);
    let renamed = client
        .call::<method::InstanceUpdate>(UpdateInstance {
            id,
            patch: InstancePatch {
                name: Some("Still starting".into()),
                ..InstancePatch::default()
            },
        })
        .await
        .unwrap()
        .instance;
    assert_eq!(renamed.name.as_str(), "Still starting");

    client
        .call::<method::InstanceStart>(StartInstance {
            instance: id.to_string(),
            wait: true,
        })
        .await
        .unwrap();
    let changed = client
        .call::<method::InstanceUpdate>(UpdateInstance {
            id,
            patch: InstancePatch {
                timezone: Some("America/Chicago".into()),
                ..InstancePatch::default()
            },
        })
        .await
        .unwrap()
        .instance;
    assert_eq!(changed.environment.timezone.as_str(), "America/Chicago");
    daemon.stop().await;
}
