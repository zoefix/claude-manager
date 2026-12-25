//! The generated text, given to the programs that read it: a real shell runs the quoted
//! `ProxyCommand`, and this computer's `ssh` parses the managed `config`. Nothing connects
//! anywhere, and `ssh` is pointed at a temporary file instead of the user's settings.

use std::fs::{self, Permissions};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;

use super::fixtures::{INSTANCE, host};
use super::host_section::{self, Platform};

const SYSTEM_SSH: &str = "/usr/bin/ssh";
/// Every character a POSIX shell or `ssh` treats specially that a file name can hold.
const AWKWARD_FOLDER: &str = "it's a \"test\" of $HOME `id` 100%h %% back\\slash #;&|<>(){}[]*?~!";

fn managed_config(program: &Path) -> String {
    let mut second = host("claude2", "/opt/cm");
    second.names.push("codex2".to_owned());
    let hosts = [host("claude1", &program.to_string_lossy()), second];
    let entries = host_section::check(&hosts, Platform::Unix).unwrap();
    host_section::config(&entries, "claude-manager.d")
}

fn proxy_command(config: &str) -> &str {
    config
        .lines()
        .find_map(|line| line.strip_prefix("  ProxyCommand "))
        .unwrap()
}

#[test]
fn a_shell_runs_the_program_at_an_awkward_path_with_its_two_arguments() {
    let dir = tempfile::TempDir::new().unwrap();
    let folder = dir.path().join(AWKWARD_FOLDER);
    fs::create_dir(&folder).unwrap();
    let program = folder.join("cm");
    fs::write(
        &program,
        "#!/bin/sh\nprintf '%s\\n' \"$0\" \"$@\" > \"$0.ran\"\n",
    )
    .unwrap();
    fs::set_permissions(&program, Permissions::from_mode(0o755)).unwrap();
    let config = managed_config(&program);
    // What ssh does with the line before a shell sees it: `%%` becomes `%`.
    let command = proxy_command(&config).replace("%%", "%");
    let record = folder.join("cm.ran");

    let mut shells_run = 0;
    for shell in ["/bin/sh", "/bin/bash", "/bin/zsh", "/bin/dash"] {
        if !Path::new(shell).exists() {
            continue;
        }
        let _ = fs::remove_file(&record);
        let mut run = Command::new(shell);
        run.arg("-c").arg(format!("exec {command}")).env_clear();
        let output = crate::std_child_output(&mut run).unwrap();
        assert!(
            output.status.success(),
            "{shell}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(
            fs::read_to_string(&record).unwrap(),
            format!("{}\nssh-proxy\n{INSTANCE}\n", program.display()),
            "{shell}"
        );
        shells_run += 1;
    }
    assert!(shells_run > 0, "no shell to try");
    assert_eq!(
        fs::read_dir(&folder).unwrap().count(),
        2,
        "nothing else ran"
    );
}

#[test]
fn this_computers_ssh_reads_the_sections_as_written() {
    if !Path::new(SYSTEM_SSH).exists() {
        return;
    }
    let dir = tempfile::TempDir::new().unwrap();
    let program = dir.path().join(AWKWARD_FOLDER).join("cm");
    let config = managed_config(&program);
    let file = dir.path().join("config");
    fs::write(&file, &config).unwrap();

    let settings = |alias: &str| {
        let mut ssh = Command::new(SYSTEM_SSH);
        // With -F, ssh reads neither the user's nor the system's settings; -G only prints.
        ssh.arg("-F")
            .arg(&file)
            .args(["-T", "-G", alias])
            .env_clear();
        let output = crate::std_child_output(&mut ssh).unwrap();
        let errors = String::from_utf8_lossy(&output.stderr).into_owned();
        assert!(output.status.success(), "{alias}: {errors}");
        assert_eq!(errors, "", "{alias}");
        String::from_utf8(output.stdout).unwrap()
    };

    let first = settings("claude1");
    let value = |key: &str| {
        let found = first
            .lines()
            .find_map(|line| line.strip_prefix(key)?.strip_prefix(' '));
        found.unwrap_or_else(|| panic!("no {key} in:\n{first}"))
    };
    for (key, expected) in [
        ("hostname", "claude1.claude-manager.invalid"),
        ("user", "george"),
        ("hostkeyalias", "claude1"),
        ("identityfile", "~/.ssh/claude-manager.d/keys/claude1"),
        ("globalknownhostsfile", "/dev/null"),
        ("identityagent", "none"),
        ("proxycommand", proxy_command(&config)),
    ] {
        assert_eq!(value(key), expected, "{key}");
    }
    // ssh prints this one with the home folder filled in.
    assert!(value("userknownhostsfile").ends_with("/.ssh/claude-manager.d/known_hosts"));
    for (key, is_on) in [
        ("identitiesonly", true),
        ("stricthostkeychecking", true),
        ("clearallforwardings", true),
        ("forwardagent", false),
        ("forwardx11", false),
        ("updatehostkeys", false),
        ("addkeystoagent", false),
    ] {
        let expected: &[&str] = if is_on {
            &["yes", "true"]
        } else {
            &["no", "false"]
        };
        assert!(expected.contains(&value(key)), "{key} is {}", value(key));
    }
    assert!(
        !first.lines().any(|line| line.starts_with("proxyjump ")),
        "{first}"
    );

    let second = settings("claude2");
    assert!(second.lines().any(|line| line == "hostkeyalias claude2"));
    assert!(
        second
            .lines()
            .any(|line| line == format!("proxycommand \"/opt/cm\" ssh-proxy {INSTANCE}"))
    );
    // Newer ones print the name they were asked for as well.
    let asked = |settings: &str| -> Vec<String> {
        let is_name = |line: &&str| !line.starts_with("host ");
        settings
            .lines()
            .filter(is_name)
            .map(str::to_owned)
            .collect()
    };
    assert_eq!(asked(&settings("codex2")), asked(&second));
    let other = settings("example.com");
    assert!(other.lines().any(|line| line == "hostname example.com"));
    assert!(!other.contains("claude-manager"), "{other}");
}

/// The block's `Include` names a file inside the real `~/.ssh`, so this test includes the
/// same sections by their path in a temporary folder instead.
#[test]
fn sections_included_first_win_and_leave_the_users_settings_as_they_were() {
    if !Path::new(SYSTEM_SSH).exists() {
        return;
    }
    let dir = tempfile::TempDir::new().unwrap();
    let managed = dir.path().join("managed config");
    fs::write(&managed, managed_config(Path::new("/opt/cm"))).unwrap();
    let users = "\
User fallback
ForwardAgent yes
Host work
  HostName work.example
Host *
  ProxyCommand hijack %h
  IdentityAgent /tmp/agent
";
    let file = dir.path().join("config");
    let included = format!("Include \"{}\"\n{users}", managed.display());
    fs::write(&file, included).unwrap();
    let alone = dir.path().join("alone");
    fs::write(&alone, users).unwrap();

    let settings = |file: &Path, alias: &str| {
        let mut ssh = Command::new(SYSTEM_SSH);
        ssh.arg("-F")
            .arg(file)
            .args(["-T", "-G", alias])
            .env_clear();
        let output = crate::std_child_output(&mut ssh).unwrap();
        assert!(
            output.status.success(),
            "{alias}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    };
    for theirs in ["work", "example.com"] {
        assert_eq!(
            settings(&file, theirs),
            settings(&alone, theirs),
            "{theirs}"
        );
    }
    let ours = settings(&file, "claude1");
    for expected in [
        "user george".to_owned(),
        "forwardagent no".to_owned(),
        "identityagent none".to_owned(),
        format!("proxycommand \"/opt/cm\" ssh-proxy {INSTANCE}"),
    ] {
        assert!(
            ours.lines().any(|line| line == expected),
            "{expected}:\n{ours}"
        );
    }
}
