//! Temporary-data archive tests; no production account or real VM is used.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use cm_model::{BackupPassword, ProxyCredentials};
use cm_platform::SecretStore;
use cm_proto::{
    AccountArchiveProgress, ArchiveOperation, ArchiveOperationTarget, ArchiveStage,
    CreateAccountArchive, ErrorCode, Event, InstancePatch, InstanceState, InstanceTarget, NewProxy,
    OpenAccountArchive, StartInstance, StopInstance, UpdateInstance, method,
};
use common::{TestDaemon, create_instance, next_event};

static ARCHIVE_TEST: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn open(path: &std::path::Path) -> OpenAccountArchive {
    OpenAccountArchive {
        path: path.to_str().unwrap().into(),
        password: BackupPassword::from("portable account password".to_owned()),
        operation: None,
    }
}

/// The reports for `operation` until one of `last`.
async fn reports_until(
    events: &mut cm_client::EventStream,
    operation: &ArchiveOperation,
    last: ArchiveStage,
) -> Vec<AccountArchiveProgress> {
    let mut seen = Vec::new();
    loop {
        let Event::AccountArchiveProgress(report) = next_event(events, |event| {
            matches!(event, Event::AccountArchiveProgress(report) if &report.operation == operation)
        })
        .await
        else {
            unreachable!()
        };
        let stage = report.stage;
        seen.push(*report);
        if stage == last {
            return seen;
        }
    }
}

#[tokio::test]
async fn a_named_export_and_inspection_report_their_stages_and_bytes() {
    let _archive_test = ARCHIVE_TEST.lock().await;
    let source = TestDaemon::start().await;
    let client = source.client().await;
    let instance = create_instance(&client, "Reported", None).await.instance;
    let folder = source.paths.instance_dir(instance.id);
    cm_platform::create_private_dir(&folder.join("keys")).unwrap();
    std::fs::write(folder.join("keys/large"), vec![7; 3 << 20]).unwrap();
    let files = tempfile::tempdir().unwrap();
    let path = std::fs::canonicalize(files.path())
        .unwrap()
        .join("reported.cmaccount");
    let mut events = client.subscribe(None).await.unwrap();
    let export = ArchiveOperation::try_from("export-reported".to_owned()).unwrap();
    let created = client
        .call::<method::AccountArchiveCreate>(CreateAccountArchive {
            instance_id: instance.id,
            path: path.to_str().unwrap().into(),
            password: open(&path).password,
            overwrite: false,
            without_browser: false,
            without_codex_worktrees: false,
            operation: Some(export.clone()),
        })
        .await
        .unwrap();
    let reports = reports_until(&mut events, &export, ArchiveStage::Verifying).await;
    let planned = [
        ArchiveStage::Preparing,
        ArchiveStage::Scanning,
        ArchiveStage::Writing,
        ArchiveStage::Verifying,
    ];
    assert_eq!(reports.last().unwrap().stages, planned);
    let order: Vec<_> = reports.iter().map(|report| report.stage).collect();
    let mut deduplicated = order.clone();
    deduplicated.dedup();
    assert_eq!(deduplicated, planned, "stages arrive in order: {order:?}");
    let writing = reports
        .iter()
        .find(|report| report.stage == ArchiveStage::Writing)
        .unwrap();
    assert_eq!(writing.total, created.summary.stored_bytes);
    assert!(
        reports
            .iter()
            .all(|report| report.total == 0 || report.done <= report.total)
    );

    let inspection = ArchiveOperation::try_from("inspect-reported".to_owned()).unwrap();
    let mut request = open(&path);
    request.operation = Some(inspection.clone());
    client
        .call::<method::AccountArchiveInspect>(request)
        .await
        .unwrap();
    let reading = reports_until(&mut events, &inspection, ArchiveStage::Reading).await;
    assert_eq!(
        reading.last().unwrap().stages,
        [ArchiveStage::Reading],
        "an inspection only reads"
    );
    let size = std::fs::metadata(&path).unwrap().len();
    let mut request = open(&path);
    request.operation = Some(inspection.clone());
    client
        .call::<method::AccountArchiveInspect>(request)
        .await
        .unwrap();
    let sized = next_event(&mut events, |event| {
        matches!(event, Event::AccountArchiveProgress(report)
            if report.operation == inspection && report.total == size)
    })
    .await;
    assert!(matches!(sized, Event::AccountArchiveProgress(_)));
    // Cancelling an operation that already ended changes nothing.
    client
        .call::<method::AccountArchiveCancel>(ArchiveOperationTarget { operation: export })
        .await
        .unwrap();
}

#[tokio::test]
async fn full_account_roundtrip_keeps_persistent_data_and_refuses_a_running_source() {
    let _archive_test = ARCHIVE_TEST.lock().await;
    let source = TestDaemon::start().await;
    let client = source.client().await;
    let proxy = common::create_proxy(&client, "Route").await;
    let instance = create_instance(&client, "Portable", Some(proxy))
        .await
        .instance;
    client
        .call::<method::InstanceUpdate>(UpdateInstance {
            id: instance.id,
            patch: InstancePatch {
                share_sessions: Some(true),
                sync_host_sessions: Some(true),
                lan_access: Some(true),
                claude_options: Some(vec!["chrome".into()]),
                ..Default::default()
            },
        })
        .await
        .unwrap();
    let folder = source.paths.instance_dir(instance.id);
    cm_platform::create_private_dir(&folder.join("keys")).unwrap();
    std::fs::write(
        folder.join("keys/id_ed25519"),
        b"unprepared account fixture key",
    )
    .unwrap();
    let files = tempfile::tempdir().unwrap();
    let path = std::fs::canonicalize(files.path())
        .unwrap()
        .join("portable.cmaccount");
    let request = CreateAccountArchive {
        instance_id: instance.id,
        path: path.to_str().unwrap().into(),
        password: open(&path).password,
        overwrite: false,
        without_browser: false,
        without_codex_worktrees: false,
        operation: None,
    };
    let foreign = common::ready_instance(&client, "Unrelated source")
        .await
        .instance;
    client
        .call::<method::InstanceStart>(StartInstance {
            instance: foreign.id.to_string(),
            wait: true,
        })
        .await
        .unwrap();
    let untouched = source.paths.instance_dir(foreign.id).join("keep-me");
    std::fs::write(&untouched, b"unrelated account data").unwrap();
    client
        .call::<method::InstanceStart>(StartInstance {
            instance: instance.id.to_string(),
            wait: true,
        })
        .await
        .unwrap();
    let error = client
        .call::<method::AccountArchiveCreate>(request.clone())
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::Busy);
    client
        .call::<method::InstanceStop>(StopInstance {
            instance: instance.id.to_string(),
            force: false,
        })
        .await
        .unwrap();
    let mut nested = request.clone();
    nested.path = std::fs::canonicalize(&folder)
        .unwrap()
        .join("nested.cmaccount")
        .to_str()
        .unwrap()
        .into();
    assert!(
        client
            .call::<method::AccountArchiveCreate>(nested.clone())
            .await
            .is_err()
    );
    assert!(!std::path::Path::new(&nested.path).exists());
    let mut short = request.clone();
    short.password = BackupPassword::from("tiny".to_owned());
    assert_eq!(
        client
            .call::<method::AccountArchiveCreate>(short)
            .await
            .unwrap_err()
            .code,
        ErrorCode::BackupPasswordTooShort
    );
    client
        .call::<method::AccountArchiveCreate>(request)
        .await
        .unwrap();
    let summary = client
        .call::<method::AccountArchiveInspect>(open(&path))
        .await
        .unwrap();
    assert!(!summary.includes_linux);
    assert_eq!(summary.schema, 3);
    assert_eq!(summary.conversation_scope, "excluded");
    assert_eq!(summary.account_id, instance.id);
    let mut wrong = open(&path);
    wrong.password = BackupPassword::from("never-log-this-password".to_owned());
    let error = client
        .call::<method::AccountArchiveInspect>(wrong)
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::BackupWrongPassword);
    assert!(!error.message.contains("never-log-this-password"));
    let destination = TestDaemon::start().await;
    let target = destination.client().await;
    let foreign_target = common::ready_instance(&target, "Unrelated destination")
        .await
        .instance;
    target
        .call::<method::InstanceStart>(StartInstance {
            instance: foreign_target.id.to_string(),
            wait: true,
        })
        .await
        .unwrap();
    let imported = target
        .call::<method::AccountArchiveImport>(open(&path))
        .await
        .unwrap();
    if summary.schema >= 3 {
        assert_ne!(imported.id, instance.id);
    } else {
        assert_eq!(imported.id, instance.id);
    }
    let settings = target
        .call::<method::InstanceGet>(InstanceTarget {
            instance: imported.id.to_string(),
        })
        .await
        .unwrap()
        .instance;
    assert!(settings.share_sessions);
    assert!(settings.sync_host_sessions);
    assert!(
        !settings.lan_access,
        "imported accounts start without LAN access"
    );
    assert_eq!(
        settings.claude_options,
        ["chrome"],
        "launch options come along"
    );
    assert_eq!(
        std::fs::read(
            destination
                .paths
                .instance_dir(imported.id)
                .join("keys/id_ed25519")
        )
        .unwrap(),
        b"unprepared account fixture key"
    );
    let duplicate = target
        .call::<method::AccountArchiveImport>(open(&path))
        .await;
    if summary.schema >= 3 {
        assert_ne!(duplicate.unwrap().id, imported.id);
    } else {
        assert_eq!(
            duplicate.unwrap_err().code,
            ErrorCode::AccountArchiveConflict
        );
    }
    assert_eq!(
        client
            .call::<method::InstanceGet>(InstanceTarget {
                instance: foreign.id.to_string()
            })
            .await
            .unwrap()
            .status
            .state,
        InstanceState::Running
    );
    assert_eq!(
        target
            .call::<method::InstanceGet>(InstanceTarget {
                instance: foreign_target.id.to_string()
            })
            .await
            .unwrap()
            .status
            .state,
        InstanceState::Running
    );
    assert_eq!(std::fs::read(untouched).unwrap(), b"unrelated account data");
    source.stop().await;
    destination.stop().await;
}

#[tokio::test]
async fn an_export_asks_for_a_proxy_again_that_is_not_stored_here() {
    let _archive_test = ARCHIVE_TEST.lock().await;
    let source = TestDaemon::start().await;
    let client = source.client().await;
    let credentials = ProxyCredentials {
        username: "user".into(),
        password: "pass".into(),
    };
    let proxy = client
        .call::<method::ProxyCreate>(NewProxy {
            name: "Route".into(),
            host: "127.0.0.1".into(),
            port: 1080,
            credentials: Some(credentials.clone()),
            link: None,
            front: None,
        })
        .await
        .unwrap()
        .id;
    let account = create_instance(&client, "Moved here", Some(proxy))
        .await
        .instance;
    let output = tempfile::tempdir().unwrap();
    let path = std::fs::canonicalize(output.path())
        .unwrap()
        .join("asked.cmaccount");
    let export = || {
        client.call::<method::AccountArchiveCreate>(CreateAccountArchive {
            instance_id: account.id,
            path: path.to_str().unwrap().into(),
            password: open(&path).password,
            overwrite: false,
            without_browser: false,
            without_codex_worktrees: false,
            operation: None,
        })
    };
    source.secrets.delete_proxy_credentials(proxy).unwrap();
    let error = export().await.unwrap_err();
    assert_eq!(error.code, ErrorCode::KeychainFailed);
    assert_eq!(error.param("reason"), Some("not_stored"), "{error:?}");
    assert_eq!(error.param("proxy"), Some("Route"), "{error:?}");
    assert!(!path.exists());

    source
        .secrets
        .set_proxy_credentials(proxy, &credentials)
        .unwrap();
    export().await.unwrap();
    assert!(path.exists());
    source.stop().await;
}

#[tokio::test]
async fn simulated_linux_disk_cannot_claim_a_real_history_exclusion_proof() {
    let _archive_test = ARCHIVE_TEST.lock().await;
    let source = TestDaemon::start().await;
    let client = source.client().await;
    let account = create_instance(&client, "Simulated disk", None)
        .await
        .instance;
    let root = source.paths.instance_dir(account.id);
    cm_platform::create_private_dir(&root.join("vm")).unwrap();
    let original = b"simulated disk retains this original history fixture";
    std::fs::write(root.join("vm/disk.img"), original).unwrap();
    let output = tempfile::tempdir().unwrap();
    let path = std::fs::canonicalize(output.path())
        .unwrap()
        .join("refused.cmaccount");
    let error = client
        .call::<method::AccountArchiveCreate>(CreateAccountArchive {
            instance_id: account.id,
            path: path.to_str().unwrap().into(),
            password: open(&path).password,
            overwrite: false,
            without_browser: false,
            without_codex_worktrees: false,
            operation: None,
        })
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::AccountArchiveUnsupported);
    assert!(!path.exists());
    assert_eq!(std::fs::read(root.join("vm/disk.img")).unwrap(), original);
    assert_eq!(
        std::fs::read_dir(source.paths.data_dir().join("account-archive-export"))
            .unwrap()
            .count(),
        0
    );
    source.stop().await;
}

#[tokio::test]
async fn claude_desktops_keyring_password_goes_with_the_copy_under_the_new_account() {
    use cm_platform::SecretStore;

    const PASSWORD: &[u8] = b"0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
    let _archive_test = ARCHIVE_TEST.lock().await;
    let source = TestDaemon::start().await;
    let client = source.client().await;
    let opened = common::ready_instance(&client, "Desktop opened")
        .await
        .instance
        .id;
    let never = common::ready_instance(&client, "Desktop never opened")
        .await
        .instance
        .id;
    source
        .secrets
        .set_desktop_keyring(&opened.to_string(), PASSWORD)
        .unwrap();
    let files = tempfile::tempdir().unwrap();
    let folder = std::fs::canonicalize(files.path()).unwrap();
    let destination = TestDaemon::start().await;
    let target = destination.client().await;
    for (id, carried) in [(opened, true), (never, false)] {
        let path = folder.join(format!("{id}.cmaccount"));
        client
            .call::<method::AccountArchiveCreate>(CreateAccountArchive {
                instance_id: id,
                path: path.to_str().unwrap().into(),
                password: open(&path).password,
                overwrite: false,
                without_browser: false,
                without_codex_worktrees: false,
                operation: None,
            })
            .await
            .unwrap();
        let imported = target
            .call::<method::AccountArchiveImport>(open(&path))
            .await
            .unwrap();
        assert_ne!(imported.id, id, "each import is a new account");
        let stored = destination
            .secrets
            .desktop_keyring(&imported.id.to_string())
            .unwrap();
        assert_eq!(
            stored.as_deref().map(Vec::as_slice),
            carried.then_some(PASSWORD)
        );
        assert!(
            destination
                .secrets
                .desktop_keyring(&id.to_string())
                .unwrap()
                .is_none()
        );
    }
    assert_eq!(
        source
            .secrets
            .desktop_keyring(&opened.to_string())
            .unwrap()
            .as_deref()
            .map(Vec::as_slice),
        Some(PASSWORD),
        "the source keeps its own"
    );
    destination.stop().await;
    source.stop().await;
}
