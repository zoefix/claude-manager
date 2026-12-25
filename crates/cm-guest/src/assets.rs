//! Helper scripts the host installs in the guest, versioned as a set.

use crate::client::GuestClient;
use crate::error::GuestError;
use crate::run::RunOpts;

/// v2: the session launcher takes the locale from `/etc/default/locale` at every start.
/// v3: `cm-mcp`, the bridge to the MCP servers of the host.
/// v4: bounded MCP handshakes and stricter attach nonces.
/// v5: persistent Claude MCP registration with guest-owned setting protection.
/// v6: account-owned MCP inventory and reversible management in the guest.
/// v7: MCP attach signals SSH output EOF while preserving the final host response.
/// v8: project-scoped native session synchronization.
/// v9: pinned session file mounts use in-process Linux syscalls.
/// v10: renamed session sources retain verified mount ownership during removal.
/// v13: preserve large transcript records, session titles, and import times.
/// v14: session placeholders and title state survive a reboot that renumbers the disk.
/// v15: conversations kept on the Linux disk move into the conversation view.
/// v17: that move reports how it went.
/// v18: MCP connections say which conversation asked (`caller`).
/// v19: the MCP registration and scan report a token of the registration's files, and
///      `cm-mcp-files` prints it alone.
/// v20: the session launcher calls Linux "the sandbox" when a folder can't be opened.
/// v21: links opened without a terminal go to Claude Desktop's display program when the
///      session is Claude Desktop's.
/// v22: sessions and login shells turn Claude Code's own updates off while the account is
///      held to one release ([`CLAUDE_PIN`]).
/// v23: and the session launcher drops the switch an SSH login read before the pin went.
/// v24: where Linux's browser is its own Google Chrome (`/etc/cm/browser`), links without a
///      terminal or Claude Desktop, and claude:// links, reach the host through the MCP
///      bridge's hub (`cm-mcp open-url`).
/// v25: that move runs at every mount of the view: before it for what is in use, then beside it.
/// v26: MCP connections say which of Codex's conversations asked (`caller.conversation`).
/// v27: the account's MCP scan can look at what one session gets alone.
/// v28: v26 and v27 together, which were each made without the other.
pub const ASSETS_VERSION: u32 = 28;
const VERSION_FILE: &str = "/etc/cm/assets-version";
const DELIMITER: &str = "CM_ASSET_END_OF_FILE";

struct Asset {
    path: &'static str,
    mode: &'static str,
    content: &'static str,
}

const ASSETS: &[Asset] = &[
    Asset {
        path: "/usr/local/libexec/cm/session",
        mode: "0755",
        content: include_str!("../assets/session"),
    },
    Asset {
        path: "/usr/local/libexec/cm/open-url",
        mode: "0755",
        content: include_str!("../assets/open-url"),
    },
    Asset {
        path: "/usr/local/bin/xdg-open",
        mode: "0755",
        content: include_str!("../assets/xdg-open"),
    },
    Asset {
        path: "/etc/profile.d/cm.sh",
        mode: "0644",
        content: include_str!("../assets/profile.sh"),
    },
    Asset {
        path: MCP_BRIDGE,
        mode: "0755",
        content: include_str!("../assets/cm-mcp"),
    },
    Asset {
        path: MCP_REGISTRATION,
        mode: "0755",
        content: include_str!("../assets/cm-mcp-sync"),
    },
    Asset {
        path: MCP_ACCOUNT,
        mode: "0755",
        content: include_str!("../assets/cm-mcp-account"),
    },
    Asset {
        path: MCP_FILES,
        mode: "0755",
        content: include_str!("../assets/cm-mcp-files"),
    },
    Asset {
        path: SESSION_SYNC,
        mode: "0755",
        content: include_str!("../assets/cm-session-sync"),
    },
    Asset {
        path: "/usr/local/libexec/cm/cm-session-mount",
        mode: "0755",
        content: include_str!("../assets/cm-session-mount"),
    },
    Asset {
        path: CONVERSATIONS_MIGRATE,
        mode: "0755",
        content: include_str!("../assets/cm-conversations-migrate"),
    },
];

/// Copies the conversations kept on the Linux disk into the conversation view: what is new or
/// changed there since the last time.
pub const CONVERSATIONS_MIGRATE: &str = "/usr/local/libexec/cm/cm-conversations-migrate";

/// The MCP bridge: `connect` for Claude Code, `hub`, `attach` and `write-config` for the host.
pub const MCP_BRIDGE: &str = "/usr/local/libexec/cm/cm-mcp";

/// Registers the host's MCP snapshot in the guest's persistent Claude configuration.
pub const MCP_REGISTRATION: &str = "/usr/local/libexec/cm/cm-mcp-sync";

/// Inventories and manages MCP configuration owned by this account, inside the guest.
pub const MCP_ACCOUNT: &str = "/usr/local/libexec/cm/cm-mcp-account";

/// Prints how the files the MCP registration reads are, as a token, without registering.
pub const MCP_FILES: &str = "/usr/local/libexec/cm/cm-mcp-files";

pub const SESSION_SYNC: &str = "/usr/local/libexec/cm/cm-session-sync";

/// Root's record of the Claude Code release the account is held to (one line, the version);
/// while it exists, the session launcher and login shells set `DISABLE_AUTOUPDATER=1`.
pub const CLAUDE_PIN: &str = "/etc/cm/claude-version";

/// Installs the scripts when the guest has a different version. Returns whether it did.
pub async fn ensure_assets(client: &GuestClient) -> Result<bool, GuestError> {
    let installed = client
        .run(
            &format!("cat {VERSION_FILE} 2>/dev/null || true"),
            RunOpts::default(),
        )
        .await?;
    if installed.stdout_text().trim() == ASSETS_VERSION.to_string() {
        return Ok(false);
    }
    let output = client.run(&install_script(""), RunOpts::sudo()).await?;
    if output.status.is_success() {
        Ok(true)
    } else {
        Err(GuestError::invalid(
            "asset installation",
            output.stderr_text(),
        ))
    }
}

/// One root shell script that writes every asset atomically, then the version.
/// `root` is empty in production and a scratch directory in tests.
pub(crate) fn install_script(root: &str) -> String {
    let mut script = String::from("set -eu\numask 022\n");
    let directories = [
        "/usr/local/libexec/cm",
        "/usr/local/bin",
        "/etc/profile.d",
        "/etc/cm",
    ];
    for directory in directories {
        script.push_str(&format!("install -d -m 0755 '{root}{directory}'\n"));
    }
    for asset in ASSETS {
        let target = format!("{root}{}", asset.path);
        script.push_str(&format!(
            "cat > '{target}.tmp' <<'{DELIMITER}'\n{}{DELIMITER}\nchmod {} '{target}.tmp'\nmv -f '{target}.tmp' '{target}'\n",
            asset.content, asset.mode
        ));
    }
    script.push_str(&format!(
        "printf '%s\\n' {ASSETS_VERSION} > '{root}{VERSION_FILE}.tmp'\nmv -f '{root}{VERSION_FILE}.tmp' '{root}{VERSION_FILE}'\n"
    ));
    script
}

#[cfg(all(test, unix))]
#[allow(clippy::disallowed_methods)] // Runs the guest scripts with /bin/sh; nothing to leak.
mod tests {
    use std::os::unix::fs::PermissionsExt;
    use std::process::Command;

    use super::*;

    #[test]
    fn interpreter_lines_pass_one_argument_at_most() {
        // Linux hands everything after the interpreter to it as one argument: `-I -S` would
        // reach Python as the single, unknown option "-I -S".
        for asset in ASSETS {
            let Some(line) = asset
                .content
                .lines()
                .next()
                .and_then(|line| line.strip_prefix("#!"))
            else {
                continue;
            };
            assert!(
                line.split_whitespace().count() <= 2,
                "{}: {line}",
                asset.path
            );
        }
    }

    #[test]
    fn assets_are_heredoc_safe() {
        for asset in ASSETS {
            assert!(asset.content.ends_with('\n'), "{}", asset.path);
            assert!(
                !asset.content.lines().any(|line| line == DELIMITER),
                "{}",
                asset.path
            );
        }
    }

    #[test]
    fn install_script_writes_every_asset() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().to_str().unwrap();
        // Too long for one argument on Linux.
        let script = directory.path().join("install");
        std::fs::write(&script, install_script(root)).unwrap();
        let status = Command::new("/bin/sh").arg(&script).status().unwrap();
        assert!(status.success());
        for asset in ASSETS {
            let path = format!("{root}{}", asset.path);
            assert_eq!(std::fs::read_to_string(&path).unwrap(), asset.content);
            let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(format!("{mode:04o}"), asset.mode, "{}", asset.path);
        }
        assert_eq!(
            std::fs::read_to_string(format!("{root}{VERSION_FILE}")).unwrap(),
            format!("{ASSETS_VERSION}\n")
        );
    }

    fn launcher(arguments: &[&str]) -> std::process::Output {
        let directory = tempfile::tempdir().expect("test directory");
        let script = directory.path().join("session");
        std::fs::write(&script, ASSETS[0].content).expect("test guest script");
        Command::new("/bin/sh")
            .arg(&script)
            .args(arguments)
            .env_remove("TERM")
            .env("HOME", directory.path())
            .output()
            .expect("test guest shell command")
    }

    #[test]
    fn launcher_enters_the_folder_and_runs_the_command() {
        let output = launcher(&[
            "-t",
            "tok",
            "-e",
            "COLORTERM=truecolor",
            "--",
            "/tmp",
            "sh",
            "-c",
            "pwd -P; echo $COLORTERM $CM_OSC_TOKEN $BROWSER",
        ]);
        assert!(output.status.success());
        let folder = std::fs::canonicalize("/tmp").unwrap();
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            format!(
                "{}\ntruecolor tok /usr/local/libexec/cm/open-url\n",
                folder.display()
            )
        );
    }

    #[test]
    fn launcher_starts_from_the_current_system_locale() {
        let directory = tempfile::tempdir().unwrap();
        let locale_file = directory.path().join("locale");
        std::fs::write(&locale_file, "LANG=de_DE.UTF-8\n").unwrap();
        let script = directory.path().join("session");
        let content = ASSETS[0]
            .content
            .replace("/etc/default/locale", locale_file.to_str().unwrap());
        std::fs::write(&script, content).unwrap();
        // As if the SSH connection had logged in before the locale changed.
        let run = |options: &[&str]| {
            let output = Command::new("/bin/sh")
                .arg(&script)
                .args(options)
                .args(["--", "/tmp", "sh", "-c", "echo $LANG ${LC_ALL:-none}"])
                .env("LANG", "en_US.UTF-8")
                .env("LC_ALL", "C")
                .env("HOME", directory.path())
                .env_remove("TERM")
                .output()
                .unwrap();
            String::from_utf8_lossy(&output.stdout).into_owned()
        };
        assert_eq!(run(&[]), "de_DE.UTF-8 none\n");
        assert_eq!(run(&["-e", "LANG=ja_JP.UTF-8"]), "ja_JP.UTF-8 none\n");
    }

    #[test]
    fn a_held_release_turns_claude_codes_own_updates_off() {
        let directory = tempfile::tempdir().unwrap();
        let pin = directory.path().join("claude-version");
        let environment = directory.path().join("environment");
        let run_with = |path: &str, inherited: Option<&str>| {
            let asset = ASSETS.iter().find(|asset| asset.path == path).unwrap();
            assert!(asset.content.contains(CLAUDE_PIN), "{path}");
            let script = directory.path().join("script");
            let content = asset
                .content
                .replace(CLAUDE_PIN, pin.to_str().unwrap())
                .replace("/etc/environment", environment.to_str().unwrap());
            std::fs::write(&script, content).unwrap();
            // The launcher runs the command; the profile is sourced, then the line runs.
            let mut command = Command::new("/bin/sh");
            command
                .arg("-c")
                .arg(r#"set -- -- /tmp sh -c 'echo "${DISABLE_AUTOUPDATER:-on}"'; . "$0"; echo "${DISABLE_AUTOUPDATER:-on}""#)
                .arg(&script)
                .env_remove("DISABLE_AUTOUPDATER")
                .env_remove("TERM")
                .env("HOME", directory.path());
            if let Some(value) = inherited {
                command.env("DISABLE_AUTOUPDATER", value);
            }
            let output = command.output().unwrap();
            String::from_utf8_lossy(&output.stdout)
                .lines()
                .next()
                .unwrap_or_default()
                .to_owned()
        };
        let run = |path: &str| run_with(path, None);
        assert_eq!(run(SESSION_LAUNCHER_PATH), "on");
        assert_eq!(run("/etc/profile.d/cm.sh"), "on");
        std::fs::write(&pin, "2.1.325\n").unwrap();
        assert_eq!(run(SESSION_LAUNCHER_PATH), "1");
        assert_eq!(run("/etc/profile.d/cm.sh"), "1");

        // Unpinned during this boot: the SSH connection still carries what PAM read before.
        std::fs::remove_file(&pin).unwrap();
        assert_eq!(run_with(SESSION_LAUNCHER_PATH, Some("1")), "on");
        // One the environment file itself sets (someone's own) stays.
        std::fs::write(&environment, "DISABLE_AUTOUPDATER=1\n").unwrap();
        assert_eq!(run_with(SESSION_LAUNCHER_PATH, Some("1")), "1");
    }

    const SESSION_LAUNCHER_PATH: &str = "/usr/local/libexec/cm/session";

    #[test]
    fn launcher_reports_missing_folders_and_bad_usage() {
        let missing = launcher(&["--", "/nonexistent/folder", "true"]);
        assert_eq!(missing.status.code(), Some(126));
        assert!(String::from_utf8_lossy(&missing.stderr).contains("/nonexistent/folder"));
        assert_eq!(
            launcher(&["-e", "1BAD", "--", "/tmp", "true"])
                .status
                .code(),
            Some(125)
        );
        assert_eq!(
            launcher(&["--", "/tmp", "no-such-command-cm"])
                .status
                .code(),
            Some(127)
        );
    }

    /// Claude Desktop's session has no terminal; its display program takes the link, but only
    /// through a socket of this user's.
    #[test]
    fn open_url_hands_links_to_claude_desktop_without_a_terminal() {
        let directory = tempfile::tempdir().expect("test directory");
        let display = directory.path().join("display");
        let said = directory.path().join("said");
        std::fs::write(
            &display,
            format!("#!/bin/sh\nprintf '%s\\n' \"$@\" > '{}'\n", said.display()),
        )
        .unwrap();
        std::fs::set_permissions(&display, std::fs::Permissions::from_mode(0o755)).unwrap();
        let script = directory.path().join("open-url");
        let content = ASSETS[1].content.replace(
            "/usr/local/libexec/cm/cm-desktop-display",
            display.to_str().unwrap(),
        );
        std::fs::write(&script, content).unwrap();
        let socket = directory.path().join("open.sock");
        let _listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
        let run = |socket: &std::path::Path| {
            Command::new("/bin/sh")
                .arg(&script)
                .arg("https://claude.ai/login?code=1")
                .env_remove("CM_OSC_TOKEN")
                .env("CM_DESKTOP_SOCKET", socket)
                .output()
                .expect("test guest shell command")
        };
        let handed = run(&socket);
        assert!(handed.status.success());
        assert_eq!(
            std::fs::read_to_string(&said).unwrap(),
            "open-url\nhttps://claude.ai/login?code=1\n"
        );
        assert!(handed.stderr.is_empty(), "nothing printed instead");
        // A plain file is no socket: the link is only printed.
        std::fs::remove_file(&said).unwrap();
        let printed = run(&display);
        assert!(printed.status.success());
        assert!(!said.exists());
        assert!(String::from_utf8_lossy(&printed.stderr).contains("https://claude.ai/login"));
    }

    #[test]
    fn open_url_falls_back_to_printing_without_a_token() {
        let directory = tempfile::tempdir().expect("test directory");
        let script = directory.path().join("open-url");
        std::fs::write(&script, ASSETS[1].content).unwrap();
        let output = Command::new("/bin/sh")
            .arg(&script)
            .arg("https://claude.ai/login")
            .env_remove("CM_OSC_TOKEN")
            .output()
            .expect("test guest shell command");
        assert!(output.status.success());
        assert!(String::from_utf8_lossy(&output.stderr).contains("https://claude.ai/login"));
    }
}
