//! Restoring settings backups against an in-process daemon with the simulated runtime.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use std::path::{Path, PathBuf};

use cm_client::Client;
use cm_model::{LanguagePreference, Provider, ProxyCredentials, Slot};
use cm_platform::SecretStore;
use cm_proto::method;
use cm_proto::{
    DeleteInstance, ErrorCode, Event, FolderState, InstallShortcuts, InstanceState, NewProxy,
    PreferencesPatch, RemoveProvider, RestoreReport, RestoredFolderState, StartInstance,
    StopInstance,
};
use common::backup::{create, restore, restore_with, rewrite};
use common::codex::{create_with, stop, view, window};
use common::{
    TestDaemon, canonical, create_instance, create_proxy, next_event, project_dir, share,
};
use secrecy::ExposeSecret;
use serde_json::json;
use tempfile::TempDir;

fn slot(number: u32) -> Slot {
    Slot::new(number).unwrap()
}

/// Everything a restore may change, for comparing before and after.
async fn configuration(client: &Client) -> serde_json::Value {
    let instances = client.call::<method::InstanceList>(()).await.unwrap();
    let proxies = client.call::<method::ProxyList>(()).await.unwrap();
    let mut folders = client.call::<method::FolderList>(()).await.unwrap();
    folders.sort_by(|a, b| a.path.cmp(&b.path));
    let preferences = client.call::<method::PrefsGet>(()).await.unwrap();
    let folders: Vec<_> = folders
        .into_iter()
        .map(|folder| json!({"path": folder.path, "instances": folder.instances, "state": folder.state}))
        .collect();
    json!({
        "instances": instances.iter().map(|view| &view.instance).collect::<Vec<_>>(),
        "proxies": proxies,
        "folders": folders,
        "preferences": preferences,
    })
}

/// A daemon with two proxies (one with credentials), accounts in slots 1 and 3, two shared
/// folders, and changed preferences, backed up to a file that outlives it.
async fn backed_up_setup(files: &TempDir, project: &Path) -> (PathBuf, serde_json::Value) {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let tokyo = client
        .call::<method::ProxyCreate>(NewProxy {
            name: "tokyo".into(),
            host: "proxy.example.com".into(),
            port: 1080,
            link: None,
            credentials: Some(ProxyCredentials {
                username: "proxy-user".into(),
                password: "proxy-password-2718".into(),
            }),
            front: None,
        })
        .await
        .unwrap()
        .id;
    let osaka = create_proxy(&client, "osaka").await;
    let one = create_instance(&client, "One", Some(tokyo)).await.instance;
    let two = create_instance(&client, "Two", Some(osaka)).await.instance;
    let three = create_instance(&client, "Three", Some(osaka))
        .await
        .instance;
    client
        .call::<method::InstanceDelete>(DeleteInstance {
            id: two.id,
            confirm: "claude2".into(),
            delete_proxy: false,
        })
        .await
        .unwrap();
    let app = project.join("app");
    let docs = project.join("docs");
    std::fs::create_dir_all(&app).unwrap();
    std::fs::create_dir_all(&docs).unwrap();
    share(&client, &app, one.id).await;
    share(&client, &app, three.id).await;
    share(&client, &docs, three.id).await;
    client
        .call::<method::PrefsUpdate>(PreferencesPatch {
            language: Some(LanguagePreference::ZhTw),
            idle_stop_minutes: Some(45),
            ..PreferencesPatch::default()
        })
        .await
        .unwrap();
    let path = files.path().join("settings.cmbackup");
    create(&client, &path).await.unwrap();
    let before = configuration(&client).await;
    daemon.stop().await;
    (path, before)
}

fn account<'a>(report: &'a RestoreReport, name: &str) -> &'a cm_proto::RestoredAccount {
    report
        .accounts
        .iter()
        .find(|account| account.name.as_str() == name)
        .unwrap()
}

#[tokio::test]
async fn a_fresh_data_folder_gets_everything_back() {
    let files = TempDir::new().unwrap();
    let project = project_dir();
    let (path, before) = backed_up_setup(&files, project.path()).await;

    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let mut events = client.subscribe(None).await.unwrap();
    let report = restore(&client, &path).await.unwrap();

    assert_eq!(configuration(&client).await, before);
    let slots: Vec<(String, Slot, bool)> = report
        .accounts
        .iter()
        .map(|account| (account.name.to_string(), account.slot, account.is_new))
        .collect();
    assert_eq!(
        slots,
        [
            ("One".into(), slot(1), true),
            ("Three".into(), slot(3), true)
        ]
    );
    assert!(
        report
            .accounts
            .iter()
            .all(|account| { account.backup_name.is_none() && account.backup_slot.is_none() })
    );
    assert!(
        report
            .proxies
            .iter()
            .all(|proxy| proxy.is_new && proxy.backup_name.is_none())
    );
    assert!(
        report
            .folders
            .iter()
            .all(|folder| folder.state == RestoredFolderState::Ok)
    );

    let proxies = client.call::<method::ProxyList>(()).await.unwrap();
    let tokyo = proxies
        .iter()
        .find(|proxy| proxy.name.as_str() == "tokyo")
        .unwrap();
    let osaka = proxies
        .iter()
        .find(|proxy| proxy.name.as_str() == "osaka")
        .unwrap();
    let credentials = daemon.secrets.proxy_credentials(tokyo.id).unwrap().unwrap();
    assert_eq!(credentials.username, "proxy-user");
    assert_eq!(credentials.password.expose_secret(), "proxy-password-2718");
    assert!(
        daemon
            .secrets
            .proxy_credentials(osaka.id)
            .unwrap()
            .is_none()
    );

    // Freed slots stay retired, and the restored accounts work.
    let next = create_instance(&client, "Later", None).await;
    assert_eq!(next.instance.slot, slot(4));
    let status = client
        .call::<method::InstanceStart>(StartInstance {
            instance: "One".into(),
            wait: true,
        })
        .await
        .unwrap();
    assert_eq!(status.state, InstanceState::Running);

    for wanted in [
        "proxy.changed",
        "instance.changed",
        "folder.changed",
        "prefs.changed",
    ] {
        next_event(&mut events, |event| match event {
            Event::ProxyChanged(_) => wanted == "proxy.changed",
            Event::InstanceChanged(_) => wanted == "instance.changed",
            Event::FolderChanged(_) => wanted == "folder.changed",
            Event::PrefsChanged(preferences) => {
                wanted == "prefs.changed" && preferences.idle_stop_minutes == 45
            }
            _ => false,
        })
        .await;
    }
    daemon.stop().await;
}

/// Whether the account `name` of a restore has Claude, and whether it has Codex.
fn has(report: &RestoreReport, name: &str) -> (bool, bool) {
    let account = account(report, name);
    (account.has_claude, account.has_codex)
}

#[tokio::test]
async fn accounts_come_back_with_the_same_of_claude_and_codex() {
    let files = TempDir::new().unwrap();
    let path = files.path().join("settings.cmbackup");
    let accounts = [
        ("Codex", &[Provider::Codex][..], (false, true)),
        ("Claude", &[Provider::Claude], (true, false)),
        ("Both", &Provider::ALL, (true, true)),
    ];
    let daemon = TestDaemon::start().await;
    let client = window(&daemon).await;
    for (name, providers, _) in accounts {
        create_with(&client, name, providers).await;
    }
    create(&client, &path).await.unwrap();
    daemon.stop().await;

    let daemon = TestDaemon::start().await;
    let client = window(&daemon).await;
    let report = restore(&client, &path).await.unwrap();
    for (name, _, expected) in accounts {
        assert_eq!(has(&report, name), expected, "{name}");
        let view = view(&client, account(&report, name).id).await;
        let instance = view.instance;
        assert_eq!((instance.has_claude, instance.has_codex), expected);
        assert_eq!(view.status.codex.is_some(), instance.has_codex, "{name}");
    }
    daemon.stop().await;
}

#[tokio::test]
async fn an_account_that_lost_claude_gets_it_back_with_its_command() {
    let files = TempDir::new().unwrap();
    let path = files.path().join("settings.cmbackup");
    let daemon = TestDaemon::start().await;
    std::fs::create_dir_all(daemon.home()).unwrap();
    std::fs::write(daemon.home().join(".zshrc"), "").unwrap();
    let client = window(&daemon).await;
    let install = InstallShortcuts {
        dir: None,
        add_to_path: false,
    };
    let installed = client.call::<method::ShortcutsInstall>(install).await;
    let command = Path::new(&installed.unwrap().dir).join("claude1");
    let has_command = || std::fs::symlink_metadata(&command).is_ok();
    let id = create_with(&client, "Both", &Provider::ALL).await;
    create(&client, &path).await.unwrap();
    let remove = RemoveProvider {
        instance: id.to_string(),
        provider: Provider::Claude,
        deletes_records: false,
    };
    let removed = client.call::<method::InstanceRemoveProvider>(remove).await;
    assert!(!removed.unwrap().instance.has_claude);
    assert!(!has_command());

    // Its Linux came up to have Claude taken out.
    stop(&client, id).await;
    let report = restore(&client, &path).await.unwrap();
    assert_eq!(has(&report, "Both"), (true, true));
    assert!(!account(&report, "Both").is_new);
    assert!(view(&client, id).await.instance.has_claude);
    assert!(has_command());
    daemon.stop().await;
}

#[tokio::test]
async fn taken_slots_and_names_are_replaced_and_reported() {
    let files = TempDir::new().unwrap();
    let project = project_dir();
    let (path, _) = backed_up_setup(&files, project.path()).await;

    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    create_proxy(&client, "tokyo").await;
    let other = create_instance(&client, "One", None).await.instance;
    assert_eq!(other.slot, slot(1));

    let report = restore(&client, &path).await.unwrap();
    let one = account(&report, "One (2)");
    assert_eq!(one.backup_name.as_ref().unwrap().as_str(), "One");
    assert_eq!(one.slot, slot(4), "the next slot after both setups' slots");
    assert_eq!(one.backup_slot, Some(slot(1)));
    let three = account(&report, "Three");
    assert_eq!((three.slot, three.backup_slot), (slot(3), None));
    let tokyo = report
        .proxies
        .iter()
        .find(|proxy| proxy.backup_name.is_some())
        .unwrap();
    assert_eq!(tokyo.name.as_str(), "tokyo (2)");

    let views = client.call::<method::InstanceList>(()).await.unwrap();
    let names: Vec<(String, Slot)> = views
        .iter()
        .map(|view| (view.instance.name.to_string(), view.instance.slot))
        .collect();
    assert!(names.contains(&("One".into(), slot(1))), "{names:?}");
    assert!(names.contains(&("One (2)".into(), slot(4))), "{names:?}");
    assert_eq!(
        create_instance(&client, "Later", None).await.instance.slot,
        slot(5)
    );

    // Restoring again finds everything in place.
    let before = configuration(&client).await;
    let again = restore(&client, &path).await.unwrap();
    assert_eq!(configuration(&client).await, before);
    assert!(again.accounts.iter().all(|account| !account.is_new));
    assert!(again.proxies.iter().all(|proxy| !proxy.is_new));
    assert_eq!(account(&again, "One (2)").slot, slot(4));
    daemon.stop().await;
}

#[tokio::test]
async fn restoring_twice_changes_nothing_more() {
    let files = TempDir::new().unwrap();
    let project = project_dir();
    let (path, before) = backed_up_setup(&files, project.path()).await;
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    restore(&client, &path).await.unwrap();
    restore(&client, &path).await.unwrap();
    assert_eq!(configuration(&client).await, before);
    let status = client.call::<method::SystemStatus>(()).await.unwrap();
    assert_eq!(status.instances, 2);
    daemon.stop().await;
}

#[tokio::test]
async fn restoring_waits_until_every_account_has_stopped() {
    let files = TempDir::new().unwrap();
    let project = project_dir();
    let (path, _) = backed_up_setup(&files, project.path()).await;
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    common::ready_instance(&client, "Busy").await;
    client
        .call::<method::InstanceStart>(StartInstance {
            instance: "Busy".into(),
            wait: true,
        })
        .await
        .unwrap();
    let before = configuration(&client).await;

    let error = restore(&client, &path).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::Busy);
    assert_eq!(configuration(&client).await, before, "nothing changed");

    client
        .call::<method::InstanceStop>(StopInstance {
            instance: "Busy".into(),
            force: false,
        })
        .await
        .unwrap();
    restore(&client, &path).await.unwrap();
    daemon.stop().await;
}

#[tokio::test]
async fn a_wrong_password_changes_nothing() {
    let files = TempDir::new().unwrap();
    let project = project_dir();
    let (path, _) = backed_up_setup(&files, project.path()).await;
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let before = configuration(&client).await;
    let error = restore_with(&client, &path, "a different password")
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::BackupWrongPassword);
    assert_eq!(configuration(&client).await, before);
    daemon.stop().await;
}

#[tokio::test]
async fn missing_and_forbidden_folders_are_kept_but_unusable() {
    let files = TempDir::new().unwrap();
    let project = project_dir();
    let (path, _) = backed_up_setup(&files, project.path()).await;
    let docs = canonical(&project.path().join("docs"));
    std::fs::remove_dir(&docs).unwrap();
    // Inside Linux it would cover /usr, so it can't be shared on this Mac.
    let private = "/usr/cm-backup-test".to_owned();
    rewrite(&path, |contents| {
        let accounts = contents["folders"][0]["accounts"].clone();
        contents["folders"]
            .as_array_mut()
            .unwrap()
            .push(json!({"path": private, "accounts": accounts}));
    });

    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let report = restore(&client, &path).await.unwrap();
    let state_of = |path: &str| {
        report
            .folders
            .iter()
            .find(|folder| folder.path == path)
            .map(|folder| folder.state)
    };
    assert_eq!(
        state_of(docs.to_str().unwrap()),
        Some(RestoredFolderState::Missing)
    );
    assert_eq!(state_of(&private), Some(RestoredFolderState::Forbidden));
    let app = canonical(&project.path().join("app"));
    assert_eq!(
        state_of(app.to_str().unwrap()),
        Some(RestoredFolderState::Ok)
    );

    let folders = client.call::<method::FolderList>(()).await.unwrap();
    for folder in &folders {
        let expected = if folder.path == app.to_str().unwrap() {
            FolderState::Ok
        } else {
            FolderState::Missing
        };
        assert_eq!(folder.state, expected, "{}", folder.path);
    }
    assert_eq!(folders.len(), 3);
    daemon.stop().await;
}
