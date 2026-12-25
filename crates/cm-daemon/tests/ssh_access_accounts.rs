//! SSH access when accounts go away or come back: deleting, removing all data, restoring a
//! backup, importing an account, and the daemon starting again. Same stand-ins as
//! `tests/ssh_access.rs`; nothing signs in to a real Linux.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use std::path::Path;
use std::sync::Arc;

use cm_daemon::{Endpoints, Options, RuntimeChoice};
use cm_instance::testing::FakeHypervisor;
use cm_model::Provider;
use cm_proto::{
    AddProvider, DeleteInstance, ErrorCode, RESET_CONFIRMATION, RemoveProvider, ResetParams,
    SshAccessState, method,
};
use common::codex::window;
use common::real::{RealDaemon, real_timing, until};
use common::ssh::{ALIAS, BLOCK, MANAGED_FOLDER, access, enable};
use common::ssh_fixture::{Fixture, names, run_once};
use common::{TestDaemon, create_instance, test_shortcuts};
use tempfile::TempDir;

#[tokio::test]
async fn deleting_the_account_or_all_data_removes_its_settings() {
    let fixture = Fixture::with_accounts(&["Work", "Keep", "Drop"]).await;
    for name in ["Work", "Keep", "Drop"] {
        // Linux is made by the first start.
        run_once(&fixture.client, name).await;
    }
    enable(&fixture.client, "Work").await.unwrap();
    assert!(fixture.managed("config").exists());
    fixture
        .client
        .call::<method::InstanceDelete>(DeleteInstance {
            id: fixture.id,
            confirm: "claude1".into(),
            delete_proxy: false,
        })
        .await
        .unwrap();
    assert!(names(&fixture.ssh_dir()).is_empty());
    assert_eq!(
        fixture
            .client
            .call::<method::SshList>(())
            .await
            .unwrap()
            .len(),
        2
    );

    // Two accounts: deleting one keeps the other's section and key.
    for name in ["Keep", "Drop"] {
        enable(&fixture.client, name).await.unwrap();
    }
    let keys = fixture.ssh_dir().join(MANAGED_FOLDER).join("keys");
    assert_eq!(
        names(&keys),
        [
            "claude2-dev",
            "claude2-dev.pub",
            "claude3-dev",
            "claude3-dev.pub"
        ]
    );
    let kept = std::fs::read(keys.join("claude2-dev")).unwrap();
    let dropped = access(&fixture.client, "claude3-dev").await;
    fixture
        .client
        .call::<method::InstanceDelete>(DeleteInstance {
            id: dropped.instance_id,
            confirm: "claude3".into(),
            delete_proxy: false,
        })
        .await
        .unwrap();
    assert_eq!(names(&keys), ["claude2-dev", "claude2-dev.pub"]);
    assert_eq!(std::fs::read(keys.join("claude2-dev")).unwrap(), kept);
    let config = std::fs::read_to_string(fixture.managed("config")).unwrap();
    assert!(config.contains("\nHost claude2-dev\n") && !config.contains("claude3-dev"));
    assert_eq!(
        std::fs::read_to_string(fixture.managed("known_hosts"))
            .unwrap()
            .lines()
            .count(),
        1
    );

    fixture
        .client
        .call::<method::SystemReset>(ResetParams {
            confirm: RESET_CONFIRMATION.into(),
        })
        .await
        .unwrap();
    assert!(names(&fixture.ssh_dir()).is_empty());
    fixture.daemon.stop().await;
}

/// The names in the managed settings, as `ssh` reads them.
fn sections(fixture: &Fixture) -> Vec<String> {
    let config = std::fs::read_to_string(fixture.managed("config")).unwrap();
    let names = config.lines().filter_map(|line| line.strip_prefix("Host "));
    names.map(str::to_owned).collect()
}

/// What people wrote with one name still works with the same key after Claude or Codex came or
/// went.
#[tokio::test]
async fn an_account_goes_by_both_names_whichever_agents_it_has() {
    let fixture = Fixture::running().await;
    enable(&fixture.client, "Work").await.unwrap();
    assert_eq!(sections(&fixture), ["claude1-dev", "codex1-dev"]);
    let key = fixture.public_key_data();

    let window = window(&fixture.daemon.daemon).await;
    let add = AddProvider {
        instance: fixture.id.to_string(),
        provider: Provider::Codex,
    };
    let added = window.call::<method::InstanceAddProvider>(add).await;
    added.unwrap();
    assert_eq!(sections(&fixture), ["claude1-dev", "codex1-dev"]);
    let remove = RemoveProvider {
        instance: fixture.id.to_string(),
        provider: Provider::Claude,
        deletes_records: false,
    };
    let removed = window.call::<method::InstanceRemoveProvider>(remove).await;
    removed.unwrap();
    assert_eq!(sections(&fixture), ["codex1-dev", "claude1-dev"]);
    let shown = access(&fixture.client, "codex1-dev").await;
    assert_eq!(shown.command, "ssh codex1-dev");
    assert_eq!(shown.state, SshAccessState::Ready);
    assert_eq!(fixture.public_key_data(), key);
    assert_eq!(fixture.keys_in_linux(), Some(vec![key]));
    fixture.daemon.stop().await;
}

#[tokio::test]
async fn the_name_nobody_sees_is_left_to_a_host_of_the_users_own() {
    let fixture = Fixture::stopped().await;
    let theirs = "Host codex1-dev\n  HostName example.com\n";
    std::fs::create_dir(fixture.ssh_dir()).unwrap();
    std::fs::write(fixture.ssh_dir().join("config"), theirs).unwrap();
    enable(&fixture.client, "Work").await.unwrap();
    assert_eq!(sections(&fixture), ["claude1-dev"]);
    assert_eq!(fixture.user_config(), format!("{BLOCK}{theirs}"));
    fixture.daemon.stop().await;
}

#[tokio::test]
async fn a_restored_account_has_no_ssh_access() {
    let fixture = Fixture::running().await;
    enable(&fixture.client, "Work").await.unwrap();
    let key = fixture.public_key_data();
    assert_eq!(fixture.keys_in_linux(), Some(vec![key.clone()]));
    fixture.stop().await;
    let backup = fixture.daemon.daemon.dir.path().join("settings.cmbackup");
    common::backup::create(&fixture.client, &backup)
        .await
        .unwrap();

    common::backup::restore(&fixture.client, &backup)
        .await
        .unwrap();
    let restored = access(&fixture.client, ALIAS).await;
    assert_eq!(restored.instance_id, fixture.id);
    assert!(!restored.enabled);
    assert_eq!(restored.state, SshAccessState::Disabled);
    assert!(names(&fixture.ssh_dir()).is_empty());

    // Its Linux still has the line; the next start takes it out.
    assert_eq!(fixture.keys_in_linux(), Some(vec![key]));
    fixture.start().await;
    until(|| fixture.keys_in_linux() == Some(Vec::new())).await;
    fixture.daemon.stop().await;
}

#[tokio::test]
async fn an_imported_account_has_no_ssh_access_and_others_keep_theirs() {
    let source = TestDaemon::start().await;
    let source_client = source.client().await;
    let proxy = common::create_proxy(&source_client, "Route").await;
    let portable = create_instance(&source_client, "Portable", Some(proxy))
        .await
        .instance;
    let files = tempfile::tempdir().unwrap();
    let path = std::fs::canonicalize(files.path())
        .unwrap()
        .join("portable.cmaccount");
    let password = cm_model::BackupPassword::from("portable account password".to_owned());
    source_client
        .call::<method::AccountArchiveCreate>(cm_proto::CreateAccountArchive {
            instance_id: portable.id,
            path: path.to_str().unwrap().into(),
            password: password.clone(),
            overwrite: false,
            without_browser: false,
            without_codex_worktrees: false,
            operation: None,
        })
        .await
        .unwrap();

    let fixture = Fixture::stopped().await;
    enable(&fixture.client, "Work").await.unwrap();
    let private = std::fs::read(fixture.managed(&format!("keys/{ALIAS}"))).unwrap();
    let imported = fixture
        .client
        .call::<method::AccountArchiveImport>(cm_proto::OpenAccountArchive {
            path: path.to_str().unwrap().into(),
            password,
            operation: None,
        })
        .await
        .unwrap();
    let listed = fixture.client.call::<method::SshList>(()).await.unwrap();
    let copy = listed
        .iter()
        .find(|access| access.instance_id == imported.id)
        .unwrap();
    assert!(!copy.enabled);
    assert_eq!(copy.state, SshAccessState::Disabled);
    assert!(access(&fixture.client, ALIAS).await.enabled);
    assert_eq!(
        std::fs::read(fixture.managed(&format!("keys/{ALIAS}"))).unwrap(),
        private
    );
    assert_eq!(fixture.user_config(), BLOCK);
    fixture.daemon.stop().await;
    source.stop().await;
}

/// A daemon on an existing data folder whose `cm` lives at `program`.
async fn restart(dir: TempDir, hypervisor: &Arc<FakeHypervisor>, program: &Path) -> TestDaemon {
    let mut shortcuts = test_shortcuts(dir.path(), "/bin/zsh");
    shortcuts.program = Some(program.to_owned());
    let runtime = RuntimeChoice::Hypervisor(Arc::clone(hypervisor) as _);
    let home = dir.path().join("mac-home");
    std::fs::create_dir_all(&home).unwrap();
    TestDaemon::launch_with(dir, move |paths, secrets, open_app| Options {
        paths: paths.clone(),
        runtime,
        secrets,
        home,
        timing: real_timing(),
        shortcuts,
        endpoints: Endpoints::unchecked(),
        open_app,
    })
    .await
}

#[tokio::test]
async fn starting_again_rewrites_the_managed_folder_for_where_cm_is_now() {
    let fixture = Fixture::stopped().await;
    std::fs::create_dir(fixture.ssh_dir()).unwrap();
    std::fs::write(fixture.ssh_dir().join("config"), "Host work\n").unwrap();
    enable(&fixture.client, "Work").await.unwrap();
    let private = std::fs::read(fixture.managed(&format!("keys/{ALIAS}"))).unwrap();
    let Fixture { daemon, client, id } = fixture;
    drop(client);
    let RealDaemon {
        daemon,
        hypervisor,
        socks: _socks,
        home: _home,
    } = daemon;
    let dir = daemon.stop().await;
    let ssh_dir = dir.path().join("home/.ssh");
    let managed = ssh_dir.join(MANAGED_FOLDER);
    // The user edited their file meanwhile; starting up must not put the block back.
    std::fs::write(ssh_dir.join("config"), "Host work\n  User me\n").unwrap();
    std::fs::write(managed.join("keys/stray"), "left behind").unwrap();

    let moved = dir.path().join("Updated App/cm");
    let daemon = restart(dir, &hypervisor, &moved).await;
    let config = std::fs::read_to_string(managed.join("config")).unwrap();
    assert!(
        config.contains(&format!(
            "\n  ProxyCommand \"{}\" ssh-proxy {id}\n",
            moved.display()
        )),
        "{config}"
    );
    assert_eq!(
        std::fs::read(managed.join(format!("keys/{ALIAS}"))).unwrap(),
        private,
        "the key stays the same"
    );
    assert_eq!(
        names(&managed.join("keys")),
        [ALIAS.to_owned(), format!("{ALIAS}.pub")]
    );
    assert_eq!(
        std::fs::read_to_string(ssh_dir.join("config")).unwrap(),
        "Host work\n  User me\n"
    );
    let client = daemon.client().await;
    let listed = access(&client, ALIAS).await;
    assert!(listed.enabled);
    assert_eq!(listed.state, SshAccessState::Error);
    assert_eq!(listed.problem.unwrap().code, ErrorCode::SshAccessDisabled);
    daemon.stop().await;
}

#[tokio::test]
async fn a_daemon_without_ssh_access_leaves_an_existing_folder_alone() {
    let dir = TempDir::new().unwrap();
    let managed = dir.path().join("home/.ssh").join(MANAGED_FOLDER);
    std::fs::create_dir_all(managed.join("keys")).unwrap();
    std::fs::write(managed.join("keys").join(ALIAS), "another daemon's key").unwrap();
    std::fs::write(dir.path().join("home/.ssh/config"), BLOCK).unwrap();
    let daemon = TestDaemon::start_in(dir, common::fast_timing()).await;
    let client = daemon.client().await;
    let account = create_instance(&client, "Work", None).await.instance;
    client
        .call::<method::InstanceDelete>(DeleteInstance {
            id: account.id,
            confirm: "claude1".into(),
            delete_proxy: false,
        })
        .await
        .unwrap();
    let dir = daemon.stop().await;
    let managed = dir.path().join("home/.ssh").join(MANAGED_FOLDER);
    assert_eq!(
        std::fs::read_to_string(managed.join("keys").join(ALIAS)).unwrap(),
        "another daemon's key"
    );
    assert_eq!(
        std::fs::read_to_string(dir.path().join("home/.ssh/config")).unwrap(),
        BLOCK
    );
}
