//! The terminal commands against real login shells (/bin/zsh, /bin/bash; fish when installed),
//! each run with a temporary home folder and crafted startup files. The user's own shell files
//! and command folders are never touched.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};

use cm_client::Client;
use cm_daemon::ShortcutOptions;
use cm_model::{ManagerName, Provider};
use cm_proto::method;
use cm_proto::{
    AddProvider, ApiError, CommandStatus, DeleteInstance, ErrorCode, InstallShortcuts, LinkState,
    RemoveProvider, Resolution, ShortcutStatus,
};
use common::codex::{create_with, window};
use common::{TestDaemon, create_instance, fast_timing, install_fake_program};

const DEV_BIN: &str = ".local/share/dev.zoe.claude-manager.dev/bin";

async fn install(client: &Client, add_to_path: bool) -> Result<ShortcutStatus, ApiError> {
    client
        .call::<method::ShortcutsInstall>(InstallShortcuts {
            dir: None,
            add_to_path,
        })
        .await
}

fn command<'a>(status: &'a ShortcutStatus, name: &str) -> &'a CommandStatus {
    status
        .commands
        .iter()
        .find(|command| command.name == name)
        .unwrap_or_else(|| panic!("no command {name} in {status:#?}"))
}

fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn executable(path: &Path) {
    write(path, "#!/bin/sh\necho other tool\n");
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

/// Installs, adds the PATH block, and uninstalls again, checking the startup file ends up
/// byte for byte as it was.
async fn round_trip(shell: &str, rc_name: &str, original: Option<&str>) {
    let daemon = TestDaemon::start_with_shell(shell).await;
    let home = daemon.home();
    let rc_file = home.join(rc_name);
    if let Some(original) = original {
        write(&rc_file, original);
    }
    let client = daemon.client().await;
    create_instance(&client, "Work", None).await;
    let bin = home.join(DEV_BIN);

    let status = install(&client, false).await.unwrap();
    assert!(status.installed);
    assert_eq!(Path::new(&status.dir), bin);
    assert_eq!(status.dir_on_path, Some(false), "{status:#?}");
    for name in ["cm", "claude1"] {
        assert_eq!(command(&status, name).link, LinkState::Installed);
        assert_eq!(
            fs::read_link(bin.join(name)).unwrap(),
            daemon.dir.path().join("app/cm")
        );
    }
    assert_eq!(
        fs::read(&rc_file).ok().as_deref(),
        original.map(str::as_bytes)
    );

    let status = install(&client, true).await.unwrap();
    assert_eq!(status.dir_on_path, Some(true), "{status:#?}");
    assert_eq!(status.rc_file.as_deref(), rc_file.to_str());
    assert_eq!(
        command(&status, "claude1").resolution,
        Some(Resolution::Ours)
    );
    assert_eq!(command(&status, "cm").resolution, Some(Resolution::Ours));
    let edited = fs::read_to_string(&rc_file).unwrap();
    assert!(edited.contains(&format!(
        "# >>> claude-manager >>>\nexport PATH=\"$HOME/{DEV_BIN}:$PATH\"\n# <<< claude-manager <<<"
    )));
    let again = install(&client, true).await.unwrap();
    assert_eq!(again.rc_file, status.rc_file);
    assert_eq!(
        fs::read_to_string(&rc_file).unwrap(),
        edited,
        "adding twice is a no-op"
    );
    let preferences = client.call::<method::PrefsGet>(()).await.unwrap();
    let recorded = preferences.shortcuts.unwrap();
    assert_eq!(recorded.rc_file_created, original.is_none());

    let status = client.call::<method::ShortcutsUninstall>(()).await.unwrap();
    assert!(!status.installed);
    assert_eq!(
        fs::read(&rc_file).ok().as_deref(),
        original.map(str::as_bytes)
    );
    assert!(fs::symlink_metadata(bin.join("cm")).is_err());
    assert!(fs::symlink_metadata(bin.join("claude1")).is_err());
    let preferences = client.call::<method::PrefsGet>(()).await.unwrap();
    assert_eq!(preferences.shortcuts, None);
    daemon.stop().await;
}

#[tokio::test]
async fn zsh_installs_and_uninstalls_leaving_zshrc_as_it_was() {
    round_trip("/bin/zsh", ".zshrc", Some("# mine\nalias ll='ls -l'\n")).await;
}

#[tokio::test]
async fn a_startup_file_without_a_final_line_break_is_restored_exactly() {
    round_trip("/bin/zsh", ".zshrc", Some("export EDITOR=vim")).await;
}

#[tokio::test]
async fn bash_uses_its_login_file_and_deletes_one_it_created() {
    round_trip("/bin/bash", ".bash_profile", None).await;
}

#[tokio::test]
async fn bash_keeps_using_an_existing_profile() {
    round_trip("/bin/bash", ".profile", Some("export A=1\n")).await;
}

#[tokio::test]
async fn accounts_get_and_lose_their_command_automatically() {
    let daemon = TestDaemon::start().await;
    write(&daemon.home().join(".zshrc"), "");
    let client = daemon.client().await;
    install(&client, false).await.unwrap();
    let bin = daemon.home().join(DEV_BIN);
    let view = create_instance(&client, "Work", None).await;
    assert!(fs::symlink_metadata(bin.join("claude1")).is_ok());
    client
        .call::<method::InstanceDelete>(DeleteInstance {
            id: view.instance.id,
            confirm: "claude1".into(),
            delete_proxy: false,
        })
        .await
        .unwrap();
    assert!(fs::symlink_metadata(bin.join("claude1")).is_err());
    assert!(fs::symlink_metadata(bin.join("cm")).is_ok());
    daemon.stop().await;
}

/// `claudeN` opens Claude Code: it is there while the account has it.
#[tokio::test]
async fn an_accounts_claude_command_comes_and_goes_with_its_claude() {
    let daemon = TestDaemon::start().await;
    write(&daemon.home().join(".zshrc"), "");
    let window = window(&daemon).await;
    install(&window, false).await.unwrap();
    let bin = daemon.home().join(DEV_BIN);
    let has_command = || fs::symlink_metadata(bin.join("claude1")).is_ok();
    let alone = create_with(&window, "Alone", &[Provider::Codex]).await;
    assert!(!has_command());
    let add = AddProvider {
        instance: alone.to_string(),
        provider: Provider::Claude,
    };
    let added = window.call::<method::InstanceAddProvider>(add).await;
    added.unwrap();
    assert!(has_command());
    let remove = RemoveProvider {
        instance: alone.to_string(),
        provider: Provider::Claude,
        deletes_records: false,
    };
    let removed = window.call::<method::InstanceRemoveProvider>(remove).await;
    removed.unwrap();
    assert!(!has_command());
    daemon.stop().await;
}

#[tokio::test]
async fn an_account_has_a_command_for_each_of_claude_and_codex() {
    let daemon = TestDaemon::start().await;
    write(&daemon.home().join(".zshrc"), "");
    let window = window(&daemon).await;
    let both = create_with(&window, "Both", &Provider::ALL).await;
    let status = install(&window, false).await.unwrap();
    let names = status.commands.iter().map(|each| each.name.as_str());
    assert!(names.eq(["cm", "claude1", "codex1"]), "{status:#?}");
    assert_eq!(command(&status, "codex1").instance, Some(both));
    assert_eq!(command(&status, "codex1").link, LinkState::Installed);

    let bin = daemon.home().join(DEV_BIN);
    let program = fs::read_link(bin.join("claude1")).unwrap();
    let has = |name: &str| fs::read_link(bin.join(name)).is_ok_and(|to| to == program);
    assert!(has("codex1"));
    let remove = RemoveProvider {
        instance: both.to_string(),
        provider: Provider::Codex,
        deletes_records: false,
    };
    let removed = window.call::<method::InstanceRemoveProvider>(remove).await;
    removed.unwrap();
    assert!(has("claude1") && !has("codex1"));
    let add = AddProvider {
        instance: both.to_string(),
        provider: Provider::Codex,
    };
    let added = window.call::<method::InstanceAddProvider>(add).await;
    added.unwrap();
    assert!(has("claude1") && has("codex1"));

    let delete = DeleteInstance {
        id: both,
        confirm: "claude1".into(),
        delete_proxy: false,
    };
    let deleted = window.call::<method::InstanceDelete>(delete).await;
    deleted.unwrap();
    assert!(!has("claude1") && !has("codex1"));
    daemon.stop().await;
}

#[tokio::test]
async fn files_it_did_not_make_are_never_replaced() {
    let daemon = TestDaemon::start().await;
    write(&daemon.home().join(".zshrc"), "");
    let client = daemon.client().await;
    create_instance(&client, "Work", None).await;
    let bin = daemon.home().join(DEV_BIN);
    write(&bin.join("claude1"), "#!/bin/sh\necho old tool\n");

    let error = install(&client, true).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::ShortcutConflict);
    assert_eq!(error.param("command"), Some("claude1"));
    assert_eq!(
        error.param("path"),
        Some(format!("~/{DEV_BIN}/claude1").as_str())
    );
    assert_eq!(
        fs::read_to_string(bin.join("claude1")).unwrap(),
        "#!/bin/sh\necho old tool\n"
    );
    assert!(
        fs::symlink_metadata(bin.join("cm")).is_err(),
        "nothing changed"
    );
    assert_eq!(
        fs::read_to_string(daemon.home().join(".zshrc")).unwrap(),
        ""
    );

    let status = client.call::<method::ShortcutsStatus>(()).await.unwrap();
    assert_eq!(command(&status, "claude1").link, LinkState::Conflict);
    client.call::<method::ShortcutsUninstall>(()).await.unwrap();
    assert!(bin.join("claude1").exists(), "uninstalling leaves it alone");
    daemon.stop().await;
}

/// An old tool's alias, a function, and another program earlier in PATH all win over the
/// links; the status says which.
async fn reports_what_runs_instead(shell: &str, rc_name: &str) {
    let daemon = TestDaemon::start_with_shell(shell).await;
    let home = daemon.home();
    executable(&home.join("first/claude3"));
    write(
        &home.join(rc_name),
        &format!(
            "echo noise from the startup file\n\
             export PATH=\"$HOME/first:$HOME/{DEV_BIN}:$PATH\"\n\
             alias claude1='echo old tool'\n\
             claude2() {{ echo function; }}\n"
        ),
    );
    let client = daemon.client().await;
    for name in ["One", "Two", "Three", "Four"] {
        create_instance(&client, name, None).await;
    }
    let status = install(&client, false).await.unwrap();
    assert_eq!(status.dir_on_path, Some(true), "{status:#?}");
    match &command(&status, "claude1").resolution {
        Some(Resolution::Alias { definition }) => assert!(definition.contains("echo old tool")),
        other => panic!("expected an alias, got {other:?}"),
    }
    assert!(matches!(
        command(&status, "claude2").resolution,
        Some(Resolution::Function { .. })
    ));
    let first = home.join("first/claude3");
    assert_eq!(
        command(&status, "claude3").resolution,
        Some(Resolution::Program {
            path: first.to_str().unwrap().into()
        })
    );
    assert_eq!(
        command(&status, "claude4").resolution,
        Some(Resolution::Ours)
    );
    assert_eq!(command(&status, "cm").resolution, Some(Resolution::Ours));
    daemon.stop().await;
}

#[tokio::test]
async fn zsh_reports_aliases_functions_and_earlier_programs() {
    reports_what_runs_instead("/bin/zsh", ".zshrc").await;
}

#[tokio::test]
async fn bash_reports_aliases_functions_and_earlier_programs() {
    reports_what_runs_instead("/bin/bash", ".bash_profile").await;
}

#[tokio::test]
async fn a_taken_cm_gives_the_manager_another_name() {
    let daemon = TestDaemon::start().await;
    let home = daemon.home();
    executable(&home.join("tools/cm"));
    write(&home.join(".zshrc"), "export PATH=\"$HOME/tools:$PATH\"\n");
    let client = daemon.client().await;
    let status = install(&client, false).await.unwrap();
    assert_eq!(status.manager_name, ManagerName::ClaudeManager);
    let bin = home.join(DEV_BIN);
    assert!(fs::symlink_metadata(bin.join("claude-manager")).is_ok());
    assert!(fs::symlink_metadata(bin.join("cm")).is_err());
    let preferences = client.call::<method::PrefsGet>(()).await.unwrap();
    assert_eq!(
        preferences.shortcuts.unwrap().name_for_cm,
        ManagerName::ClaudeManager
    );
    daemon.stop().await;
}

#[tokio::test]
async fn startup_files_that_link_outside_home_are_refused() {
    let daemon = TestDaemon::start().await;
    let elsewhere = tempfile::TempDir::new().unwrap();
    let target = elsewhere.path().join("zshrc");
    write(&target, "export A=1\n");
    symlink(&target, daemon.home().join(".zshrc")).unwrap();
    let client = daemon.client().await;
    let error = install(&client, true).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::ShellConfigNotWritable);
    assert_eq!(error.param("file"), Some("~/.zshrc"));
    assert_eq!(fs::read_to_string(&target).unwrap(), "export A=1\n");
    assert!(
        fs::symlink_metadata(daemon.home().join(DEV_BIN).join("cm")).is_err(),
        "nothing changed"
    );
    daemon.stop().await;
}

#[tokio::test]
async fn links_are_repaired_at_startup_after_the_app_moves() {
    let daemon = TestDaemon::start().await;
    write(&daemon.home().join(".zshrc"), "");
    let client = daemon.client().await;
    create_instance(&client, "Work", None).await;
    install(&client, false).await.unwrap();
    drop(client);
    let dir = daemon.stop().await;

    // The app moves; its old place is gone.
    let moved: PathBuf = dir.path().join("moved/cm");
    install_fake_program(&moved);
    fs::remove_dir_all(dir.path().join("app")).unwrap();
    let shortcuts = ShortcutOptions {
        home: dir.path().join("home"),
        shell: Some("/bin/zsh".into()),
        program: Some(moved.clone()),
        ssh: None,
    };
    let daemon = TestDaemon::launch(dir, fast_timing(), shortcuts).await;
    let bin = daemon.home().join(DEV_BIN);
    for name in ["cm", "claude1"] {
        assert_eq!(fs::read_link(bin.join(name)).unwrap(), moved, "{name}");
    }
    let preferences = daemon
        .client()
        .await
        .call::<method::PrefsGet>(())
        .await
        .unwrap();
    assert_eq!(
        preferences.shortcuts.unwrap().program.as_deref(),
        moved.to_str(),
        "the new place is on record for the next move"
    );
    daemon.stop().await;
}

#[tokio::test]
async fn moving_to_another_folder_keeps_the_name_and_leaves_nothing_behind() {
    let daemon = TestDaemon::start().await;
    let home = daemon.home();
    let original = "# mine\n";
    write(&home.join(".zshrc"), original);
    let client = daemon.client().await;
    create_instance(&client, "Work", None).await;
    install(&client, true).await.unwrap();

    let elsewhere = home.join("bin");
    let status = client
        .call::<method::ShortcutsInstall>(InstallShortcuts {
            dir: Some(elsewhere.to_str().unwrap().into()),
            add_to_path: true,
        })
        .await
        .unwrap();
    assert_eq!(
        status.manager_name,
        ManagerName::Cm,
        "its own old cm doesn't count"
    );
    assert_eq!(status.dir_on_path, Some(true), "{status:#?}");
    assert_eq!(
        command(&status, "claude1").resolution,
        Some(Resolution::Ours)
    );
    assert!(fs::symlink_metadata(home.join(DEV_BIN).join("cm")).is_err());
    let zshrc = fs::read_to_string(home.join(".zshrc")).unwrap();
    assert_eq!(
        zshrc.matches("# >>> claude-manager >>>").count(),
        1,
        "{zshrc}"
    );
    assert!(zshrc.contains("export PATH=\"$HOME/bin:$PATH\""), "{zshrc}");

    client.call::<method::ShortcutsUninstall>(()).await.unwrap();
    assert_eq!(fs::read_to_string(home.join(".zshrc")).unwrap(), original);
    assert!(fs::read_dir(&elsewhere).unwrap().next().is_none());
    daemon.stop().await;
}

#[tokio::test]
async fn switching_shells_moves_the_path_line_to_the_new_startup_file() {
    let daemon = TestDaemon::start_with_shell("/bin/bash").await;
    let home = daemon.home();
    write(&home.join(".bash_profile"), "export A=1\n");
    write(&home.join(".zshrc"), "export B=2\n");
    let client = daemon.client().await;
    install(&client, true).await.unwrap();
    assert!(
        fs::read_to_string(home.join(".bash_profile"))
            .unwrap()
            .contains("claude-manager")
    );
    drop(client);
    let dir = daemon.stop().await;

    // The user switched their login shell to zsh.
    let shortcuts = ShortcutOptions {
        home: dir.path().join("home"),
        shell: Some("/bin/zsh".into()),
        program: Some(dir.path().join("app/cm")),
        ssh: None,
    };
    let daemon = TestDaemon::launch(dir, fast_timing(), shortcuts).await;
    let client = daemon.client().await;
    let status = install(&client, true).await.unwrap();
    assert_eq!(status.dir_on_path, Some(true), "{status:#?}");
    assert_eq!(status.rc_file.as_deref(), home.join(".zshrc").to_str());
    assert_eq!(
        fs::read_to_string(home.join(".bash_profile")).unwrap(),
        "export A=1\n"
    );
    client.call::<method::ShortcutsUninstall>(()).await.unwrap();
    assert_eq!(
        fs::read_to_string(home.join(".zshrc")).unwrap(),
        "export B=2\n"
    );
    daemon.stop().await;
}

#[tokio::test]
async fn another_tools_dangling_cm_is_left_alone() {
    let daemon = TestDaemon::start().await;
    write(&daemon.home().join(".zshrc"), "");
    let bin = daemon.home().join(DEV_BIN);
    fs::create_dir_all(&bin).unwrap();
    symlink("/nowhere/venv/bin/cm", bin.join("cm")).unwrap();
    let client = daemon.client().await;
    let status = install(&client, false).await.unwrap();
    assert_eq!(status.manager_name, ManagerName::ClaudeManager);
    client.call::<method::ShortcutsUninstall>(()).await.unwrap();
    assert_eq!(
        fs::read_link(bin.join("cm")).unwrap(),
        Path::new("/nowhere/venv/bin/cm")
    );
    daemon.stop().await;
}

#[tokio::test]
async fn fish_gets_a_file_of_its_own() {
    let Some(fish) = ["/opt/homebrew/bin/fish", "/usr/local/bin/fish", "/bin/fish"]
        .into_iter()
        .find(|path| Path::new(path).is_file())
    else {
        eprintln!("fish is not installed; skipping");
        return;
    };
    let daemon = TestDaemon::start_with_shell(fish).await;
    let client = daemon.client().await;
    let status = install(&client, true).await.unwrap();
    let file = daemon
        .home()
        .join(".config/fish/conf.d/claude-manager.fish");
    assert_eq!(status.rc_file.as_deref(), file.to_str());
    assert_eq!(status.dir_on_path, Some(true), "{status:#?}");
    client.call::<method::ShortcutsUninstall>(()).await.unwrap();
    assert!(!file.exists());
    daemon.stop().await;
}
