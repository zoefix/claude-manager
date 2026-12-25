//! `cm guard`: what the git guard took out of a shared repository, and putting it back.
#![cfg(unix)]
#![allow(clippy::unwrap_used)]

mod common;

use std::path::Path;
use std::time::Duration;

use cm_proto::StartInstance;
use cm_proto::method;
use common::{TestDaemon, output};

const STEP: Duration = Duration::from_millis(10);

async fn cm(daemon: &TestDaemon, args: &[&str]) -> (Option<i32>, String, String) {
    let mut command = daemon.cm(daemon.dir.path());
    command.arg("guard").args(args);
    let result = output(command).await;
    (
        result.status.code(),
        String::from_utf8_lossy(&result.stdout).into_owned(),
        String::from_utf8_lossy(&result.stderr).into_owned(),
    )
}

/// Polls until `condition` holds, for at most ten seconds.
async fn eventually(condition: impl Fn() -> bool) {
    for _ in 0..1000 {
        if condition() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("condition not met in time");
}

fn is_guarding_a_writer(daemon: &TestDaemon) -> bool {
    let folders = daemon.paths.data_dir().join("guard/folders");
    std::fs::read_dir(folders).is_ok_and(|entries| {
        entries.filter_map(Result::ok).any(|entry| {
            std::fs::read_to_string(entry.path()).is_ok_and(|text| text.contains("\"epoch\":{"))
        })
    })
}

fn git_folder(path: &Path) {
    std::fs::create_dir_all(path.join("objects")).unwrap();
    std::fs::create_dir_all(path.join("refs")).unwrap();
    std::fs::write(path.join("HEAD"), "ref: refs/heads/main\n").unwrap();
    std::fs::write(path.join("config"), "[core]\n\tbare = false\n").unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[cfg_attr(target_os = "linux", ignore = "macOS only: Linux watches no folder")]
async fn lists_and_puts_back_what_the_guard_took_out() {
    let (daemon, project) = TestDaemon::with_account(STEP).await;
    let (status, stdout, stderr) = cm(&daemon, &["list"]).await;
    assert_eq!(status, Some(0), "{stderr}");
    assert!(stdout.contains("hasn't taken anything"), "{stdout}");

    git_folder(&project.path().join(".git"));
    let client = daemon.client().await;
    client
        .call::<method::InstanceStart>(StartInstance {
            instance: "Test".into(),
            wait: true,
        })
        .await
        .unwrap();
    eventually(|| is_guarding_a_writer(&daemon)).await;
    let config = project.path().join(".git/config");
    std::fs::write(
        &config,
        "[core]\n\tbare = false\n\tfsmonitor = /tmp/planted\n",
    )
    .unwrap();
    eventually(|| std::fs::read_to_string(&config).unwrap() == "[core]\n\tbare = false\n").await;

    let (status, stdout, stderr) = cm(&daemon, &["list"]).await;
    assert_eq!(status, Some(0), "{stderr}");
    assert!(stdout.starts_with("1  "), "{stdout}");
    assert!(
        stdout.contains("Took out the git settings core.fsmonitor"),
        "{stdout}"
    );
    assert!(
        stdout.contains("could be changed by claude1 · can be put back"),
        "{stdout}"
    );
    assert!(stdout.contains("guard restore <number>"), "{stdout}");

    let (status, stdout, _) = cm(&daemon, &["list", "--json"]).await;
    assert_eq!(status, Some(0));
    let items: serde_json::Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(items[0]["kind"], "config");
    assert_eq!(items[0]["details"][0], "core.fsmonitor");

    let (status, stdout, stderr) = cm(&daemon, &["restore", "1"]).await;
    assert_eq!(status, Some(0), "{stderr}");
    assert!(stdout.starts_with("Put item 1 back: "), "{stdout}");
    assert!(
        std::fs::read_to_string(&config)
            .unwrap()
            .contains("fsmonitor")
    );

    let (status, _, stderr) = cm(&daemon, &["restore", "1"]).await;
    assert_ne!(status, Some(0));
    assert!(stderr.contains("Item 1 can't be put back"), "{stderr}");
    daemon.stop().await;
}
