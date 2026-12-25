use std::path::Path;

use super::super::fixtures::{HOST_KEY_DATA, INSTANCE, PROGRAM, host};
use super::*;

fn quoted(program: &str, platform: Platform) -> Option<String> {
    quoted_program(Path::new(program), platform)
}

fn rejected(host: &SshHost) -> &'static str {
    match check(std::slice::from_ref(host), Platform::Unix) {
        Err(SshConfigError::InvalidHost { alias, what }) => {
            assert_eq!(alias, host.alias);
            what
        }
        other => panic!("{:?} was not refused: {:?}", host.alias, other.map(drop)),
    }
}

#[test]
fn writes_one_section_per_account_as_specified() {
    let hosts = [host("claude1", PROGRAM), host("claude12-dev", "/opt/cm")];
    let entries = check(&hosts, Platform::Unix).unwrap();
    let expected = format!(
        r#"{HEADER}
Host claude1
  IgnoreUnknown IdentityAgent,UpdateHostKeys,AddKeysToAgent
  HostName claude1.claude-manager.invalid
  User george
  ProxyCommand "/Applications/Claude Manager.app/Contents/MacOS/cm" ssh-proxy {INSTANCE}
  ProxyJump none
  IdentityFile "~/.ssh/claude-manager.d/keys/claude1"
  IdentitiesOnly yes
  IdentityAgent none
  AddKeysToAgent no
  UserKnownHostsFile "~/.ssh/claude-manager.d/known_hosts"
  GlobalKnownHostsFile /dev/null
  HostKeyAlias claude1
  StrictHostKeyChecking yes
  UpdateHostKeys no
  ForwardAgent no
  ForwardX11 no
  ClearAllForwardings yes

Host claude12-dev
  IgnoreUnknown IdentityAgent,UpdateHostKeys,AddKeysToAgent
  HostName claude12-dev.claude-manager.invalid
  User george
  ProxyCommand "/opt/cm" ssh-proxy {INSTANCE}
  ProxyJump none
  IdentityFile "~/.ssh/claude-manager.d/keys/claude12-dev"
  IdentitiesOnly yes
  IdentityAgent none
  AddKeysToAgent no
  UserKnownHostsFile "~/.ssh/claude-manager.d/known_hosts"
  GlobalKnownHostsFile /dev/null
  HostKeyAlias claude12-dev
  StrictHostKeyChecking yes
  UpdateHostKeys no
  ForwardAgent no
  ForwardX11 no
  ClearAllForwardings yes
"#
    );
    assert_eq!(config(&entries, "claude-manager.d"), expected);
    assert!(
        config(&entries, "claude-manager-dev.d")
            .contains("\n  UserKnownHostsFile \"~/.ssh/claude-manager-dev.d/known_hosts\"\n")
    );
    assert_eq!(config(&[], "claude-manager.d"), HEADER);
}

#[test]
fn known_hosts_names_each_host_key_by_its_alias_without_the_comment() {
    let mut other = host("claude2", PROGRAM);
    other.host_key = format!("  ssh-ed25519   {HOST_KEY_DATA}");
    let hosts = [host("claude1", PROGRAM), other];
    let entries = check(&hosts, Platform::Unix).unwrap();
    assert_eq!(
        known_hosts(&entries),
        format!("claude1 ssh-ed25519 {HOST_KEY_DATA}\nclaude2 ssh-ed25519 {HOST_KEY_DATA}\n")
    );
    assert_eq!(known_hosts(&[]), "");
}

#[test]
fn every_name_of_an_account_leads_to_the_same_linux_with_the_same_key() {
    let mut account = host("claude2", PROGRAM);
    account.names = ["codex2", "claude2"].map(str::to_owned).into();
    let hosts = [host("claude1", PROGRAM), account];
    let entries = check(&hosts, Platform::Unix).unwrap();
    let text = config(&entries, "claude-manager.d");
    let sections: Vec<&str> = text.split("\nHost ").skip(1).collect();
    let [_, codex, claude] = sections[..] else {
        panic!("one section for each name:\n{text}");
    };
    let settings = claude.trim_end().strip_prefix("claude2\n").unwrap();
    assert_eq!(codex.trim_end().strip_prefix("codex2\n").unwrap(), settings);
    assert!(settings.contains("\n  HostKeyAlias claude2\n"));
    assert!(settings.contains("/keys/claude2\"\n"));
    assert_eq!(known_hosts(&entries).lines().count(), 2);
}

#[test]
fn every_name_names_one_account() {
    let with_names = |alias: &str, names: &[&str]| {
        let mut host = host(alias, PROGRAM);
        host.names = names.iter().map(|&name| name.to_owned()).collect();
        host
    };
    assert_eq!(rejected(&with_names("claude1", &[])), "name");
    for name in ["", "codex 1", "codex*", "codex1\nHost *", "Codex1"] {
        assert_eq!(
            rejected(&with_names("claude1", &["claude1", name])),
            "name",
            "{name:?}"
        );
    }
    let hosts = [
        with_names("claude1", &["claude1", "codex1"]),
        with_names("claude2", &["claude2", "codex1"]),
    ];
    assert!(matches!(
        check(&hosts, Platform::Unix),
        Err(SshConfigError::InvalidHost { alias, what: "name (used twice)" }) if alias == "claude2"
    ));
}

#[test]
fn quotes_the_program_for_ssh_and_for_the_shell() {
    for (program, expected) in [
        ("/usr/local/bin/cm", r#""/usr/local/bin/cm""#),
        (
            PROGRAM,
            r#""/Applications/Claude Manager.app/Contents/MacOS/cm""#,
        ),
        (r#"/opt/my "own" tools/cm"#, r#""/opt/my \"own\" tools/cm""#),
        ("/opt/it's mine/cm", r#""/opt/it's mine/cm""#),
        (
            r"/opt/$HOME/`id`/back\slash/cm",
            r#""/opt/\$HOME/\`id\`/back\\slash/cm""#,
        ),
        ("/opt/100%/%h/cm", r#""/opt/100%%/%%h/cm""#),
        ("/opt/a # b;c&d|e (f)/cm", r#""/opt/a # b;c&d|e (f)/cm""#),
        ("/opt/\u{5de5}\u{5177}/cm", "\"/opt/\u{5de5}\u{5177}/cm\""),
    ] {
        assert_eq!(quoted(program, Platform::Unix).as_deref(), Some(expected));
    }
}

#[test]
fn windows_programs_take_forward_slashes() {
    for (program, expected) in [
        (
            r"C:\Program Files\Claude Manager\cm.exe",
            r#""C:/Program Files/Claude Manager/cm.exe""#,
        ),
        (
            r"\\?\D:\Claude Manager\cm.exe",
            r#""D:/Claude Manager/cm.exe""#,
        ),
        ("c:/tools/cm.exe", r#""c:/tools/cm.exe""#),
        (
            r"C:\Users\me's (x86) 50%\cm.exe",
            r#""C:/Users/me's (x86) 50%%/cm.exe""#,
        ),
        (r"C:\$Recycle`\cm.exe", r#""C:/$Recycle`/cm.exe""#),
    ] {
        assert_eq!(
            quoted(program, Platform::Windows).as_deref(),
            Some(expected)
        );
    }
    for program in [
        r"\\server\share\cm.exe",
        r"\\?\UNC\server\share\cm.exe",
        r"cm.exe",
        r"C:cm.exe",
        r"\tools\cm.exe",
        "/usr/local/bin/cm",
        "C:\\tools\\\"cm\".exe",
        "C:\\tools\\cm\n.exe",
    ] {
        assert_eq!(quoted(program, Platform::Windows), None, "{program:?}");
    }
}

#[test]
fn refuses_programs_no_quoting_keeps_on_one_line() {
    let long = format!("/{}", "x".repeat(MAX_PROGRAM_LEN));
    for program in [
        "",
        "cm",
        "./cm",
        "~/bin/cm",
        "/opt/line\nbreak/cm",
        "/opt/carriage\rreturn/cm",
        "/opt/nul\0/cm",
        "/opt/escape\u{1b}[0m/cm",
        "/opt/next\u{85}line/cm",
        r"C:\Program Files\Claude Manager\cm.exe",
        long.as_str(),
    ] {
        assert_eq!(quoted(program, Platform::Unix), None, "{program:?}");
        assert_eq!(rejected(&host("claude1", program)), "program path");
    }
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        let not_text = Path::new(std::ffi::OsStr::from_bytes(b"/opt/\xff/cm"));
        assert_eq!(quoted_program(not_text, Platform::Unix), None);
    }
}

#[test]
fn refuses_anything_that_would_leave_its_line_or_its_file() {
    for alias in [
        "",
        "Claude1",
        "1claude",
        "claude 1",
        "claude*",
        "claude?",
        "!claude1",
        "claude1,x",
        "claude/1",
        "claude.1",
        "../claude1",
        "claude1\nHost *",
        "claude\u{e9}",
        "claude1 #",
        "claude%h",
    ] {
        assert_eq!(rejected(&host(alias, PROGRAM)), "alias", "{alias:?}");
    }
    assert_eq!(
        rejected(&host(&"a".repeat(MAX_ALIAS_LEN + 1), PROGRAM)),
        "alias"
    );
    check(&[host(&"a".repeat(MAX_ALIAS_LEN), PROGRAM)], Platform::Unix).unwrap();

    for user in [
        "",
        "George",
        "0day",
        "-oProxyCommand=x",
        "a b",
        "a\nb",
        "a%u",
        "a@b",
        "root;id",
    ] {
        let mut host = host("claude1", PROGRAM);
        host.user = user.to_owned();
        assert_eq!(rejected(&host), "user name", "{user:?}");
    }
    let mut long = host("claude1", PROGRAM);
    long.user = "u".repeat(MAX_USER_LEN + 1);
    assert_eq!(rejected(&long), "user name");

    let key = format!("ssh-ed25519 {HOST_KEY_DATA}");
    for line in [
        String::new(),
        "ssh-ed25519".to_owned(),
        format!("{key}\nclaude2 {key}"),
        format!("ssh-ed25519\t{HOST_KEY_DATA}"),
        format!("ssh ed25519 {HOST_KEY_DATA}"),
        format!("ssh-ed25519 {HOST_KEY_DATA}*"),
        format!("ssh-ed25519 {}", &HOST_KEY_DATA[..64]),
        format!("ssh-ed25519 {}", HOST_KEY_DATA.replace("AAAAC3", "AAAAB3")),
        format!("ssh-rsa {HOST_KEY_DATA}"),
        format!("@cert-authority * {key}"),
        format!("{key} {}", "c".repeat(MAX_KEY_LINE_LEN)),
    ] {
        let mut wrong_host_key = host("claude1", PROGRAM);
        wrong_host_key.host_key = line.clone();
        assert_eq!(rejected(&wrong_host_key), "host key", "{line:?}");
        let mut wrong_public_key = host("claude1", PROGRAM);
        wrong_public_key.public_key = line.clone();
        assert_eq!(rejected(&wrong_public_key), "public key", "{line:?}");
    }

    for key in [
        String::new(),
        "key\0".to_owned(),
        "k".repeat(MAX_PRIVATE_KEY_LEN + 1),
    ] {
        let mut host = host("claude1", PROGRAM);
        host.private_key = zeroize::Zeroizing::new(key);
        assert_eq!(rejected(&host), "private key");
    }
}

#[test]
fn one_alias_names_one_account() {
    let hosts = [
        host("claude1", PROGRAM),
        host("claude2", PROGRAM),
        host("claude1", PROGRAM),
    ];
    assert!(matches!(
        check(&hosts, Platform::Unix),
        Err(SshConfigError::InvalidHost { alias, what: "alias (used twice)" }) if alias == "claude1"
    ));
}

#[test]
fn errors_and_debug_output_never_show_a_private_key() {
    let mut secret = host("claude1", PROGRAM);
    secret.private_key = zeroize::Zeroizing::new("TOP-SECRET\0".to_owned());
    let debug = format!("{secret:?}");
    assert!(
        debug.contains("claude1") && !debug.contains("TOP-SECRET"),
        "{debug}"
    );
    let error = check(&[secret], Platform::Unix).map(drop).unwrap_err();
    assert!(!format!("{error} {error:?}").contains("TOP-SECRET"));
}
