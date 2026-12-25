//! `cm ssh` and `cm ssh-proxy` against the real background service with simulated accounts,
//! whose SSH settings live in a temporary home folder. The service's `ssh` program is a
//! path that does not exist, so access never turns on here: these tests pin how the two
//! sides agree on every refusal, not a working connection.

use std::os::unix::fs::PermissionsExt;
use std::time::Duration;

use cm_model::LanguagePreference;
use cm_proto::method;
use cm_proto::{NewInstance, NewProxy, PreferencesPatch, ResourcesPatch};
use serde_json::Value;

use crate::common::{TestDaemon, output};
use crate::endpoint::text;

const STEP: Duration = Duration::from_millis(10);

/// An English-speaking service with one stopped account, `Test` (claude1), sharing nothing.
async fn with_account() -> (TestDaemon, String) {
    let daemon = TestDaemon::start(STEP).await;
    let client = daemon.client().await;
    client
        .call::<method::PrefsUpdate>(PreferencesPatch {
            language: Some(LanguagePreference::En),
            ..PreferencesPatch::default()
        })
        .await
        .unwrap();
    let proxy = client
        .call::<method::ProxyCreate>(NewProxy {
            name: "fake".into(),
            host: "127.0.0.1".into(),
            port: 1080,
            credentials: None,
            link: None,
            front: None,
        })
        .await
        .unwrap();
    let view = client
        .call::<method::InstanceCreate>(NewInstance {
            name: "Test".into(),
            proxy_id: Some(proxy.id),
            color: None,
            timezone: Some("UTC".into()),
            locale: None,
            follow_proxy_region: None,
            resources: ResourcesPatch::default(),
            share_sessions: false,
            sync_host_sessions: false,
            claude_version: None,
            has_claude: true,
            has_codex: false,
        })
        .await
        .unwrap();
    (daemon, view.instance.id.to_string())
}

async fn cm(daemon: &TestDaemon, args: &[&str]) -> std::process::Output {
    let mut command = daemon.cm(daemon.dir.path());
    command.args(args).write_stdin("");
    output(command).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn access_starts_off_and_every_way_in_says_so() {
    let (daemon, id) = with_account().await;

    let listed = cm(&daemon, &["ssh", "list"]).await;
    assert_eq!(listed.status.code(), Some(0), "{}", text(&listed.stderr));
    let stdout = text(&listed.stdout);
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(
        lines[0].split_whitespace().collect::<Vec<_>>(),
        ["ACCOUNT", "SSH", "HOST", "CONNECT", "WITH", "STATUS"]
    );
    assert_eq!(
        lines[1].split_whitespace().collect::<Vec<_>>(),
        ["Test", "claude1-dev", "—", "Off"]
    );
    assert_eq!(
        lines[2],
        "Turn it on for an account with `cm ssh enable <account>`."
    );

    let json = cm(&daemon, &["ssh", "list", "--json"]).await;
    let accesses: Value = serde_json::from_slice(&json.stdout).unwrap();
    assert_eq!(accesses[0]["instanceId"], id.as_str());
    assert_eq!(accesses[0]["alias"], "claude1-dev");
    assert_eq!(accesses[0]["enabled"], false);
    assert_eq!(accesses[0]["state"], "disabled");

    for account in [id.as_str(), "Test"] {
        let refused = cm(&daemon, &["ssh-proxy", account]).await;
        assert_eq!(refused.status.code(), Some(125), "{account}");
        assert_eq!(text(&refused.stdout), "", "{account}");
        assert_eq!(
            text(&refused.stderr),
            "cm ssh-proxy: SSH access is off for this account\n"
        );
    }
    let unknown = cm(&daemon, &["ssh-proxy", "Nobody"]).await;
    assert_eq!(unknown.status.code(), Some(125));
    assert_eq!(text(&unknown.stderr), "cm ssh-proxy: no such account\n");

    let tested = cm(&daemon, &["ssh", "test", "Test"]).await;
    assert_eq!(tested.status.code(), Some(125));
    assert!(
        text(&tested.stderr).starts_with("Error: SSH access is turned off for this account\n"),
        "{}",
        text(&tested.stderr)
    );

    let disabled = cm(&daemon, &["ssh", "disable", "claude1"]).await;
    assert_eq!(
        disabled.status.code(),
        Some(0),
        "{}",
        text(&disabled.stderr)
    );
    assert_eq!(
        text(&disabled.stdout),
        "SSH access is off for Test. `ssh claude1-dev` no longer connects.\n"
    );
    daemon.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn turning_access_on_fails_cleanly_and_changes_nothing() {
    let (daemon, _) = with_account().await;
    let settings = daemon.home().join(".ssh");

    // Without an ssh program to check the settings with.
    let refused = cm(&daemon, &["ssh", "enable", "Test"]).await;
    assert_eq!(refused.status.code(), Some(125));
    assert_eq!(text(&refused.stdout), "");
    assert!(
        text(&refused.stderr).starts_with("Error: This Mac has no ssh program\n"),
        "{}",
        text(&refused.stderr)
    );
    assert!(!settings.exists(), "SSH settings were written");

    let all = cm(&daemon, &["ssh", "enable", "--all"]).await;
    assert_eq!(all.status.code(), Some(125));
    assert_eq!(text(&all.stdout), "SSH access is on for 0 of 1 accounts.\n");
    assert!(
        text(&all.stderr).starts_with("Test\nError: "),
        "{}",
        text(&all.stderr)
    );
    assert!(!settings.exists(), "SSH settings were written");

    // A host of the user's own under the same name is never replaced.
    std::fs::create_dir(&settings).unwrap();
    std::fs::set_permissions(&settings, std::fs::Permissions::from_mode(0o700)).unwrap();
    let own = "Host claude1-dev\n  HostName example.invalid\n";
    std::fs::write(settings.join("config"), own).unwrap();
    std::fs::set_permissions(
        settings.join("config"),
        std::fs::Permissions::from_mode(0o600),
    )
    .unwrap();
    let conflict = cm(&daemon, &["ssh", "enable", "Test"]).await;
    assert_eq!(conflict.status.code(), Some(125));
    let stderr = text(&conflict.stderr);
    assert!(
        stderr.starts_with("Error: Your SSH settings already have a host named claude1-dev\n"),
        "{stderr}"
    );
    assert_eq!(
        std::fs::read_to_string(settings.join("config")).unwrap(),
        own
    );
    let entries: Vec<_> = std::fs::read_dir(&settings)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(entries, ["config"]);

    let listed = cm(&daemon, &["ssh", "list", "--json"]).await;
    let accesses: Value = serde_json::from_slice(&listed.stdout).unwrap();
    assert_eq!(accesses[0]["state"], "disabled");
    daemon.stop().await;
}
