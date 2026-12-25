//! Which of Claude and Codex an account has, from the command line: `cm create --with`,
//! `cm edit --add` and `cm edit --remove`, which asks first.
#![cfg(unix)]
#![allow(clippy::unwrap_used)]

mod common;

use std::time::Duration;

use cm_client::Client;
use cm_model::Instance;
use cm_proto::{InstanceTarget, InstanceView, method};
use common::pty::Terminal;
use common::{TestDaemon, output};
use tempfile::TempDir;

const STEP: Duration = Duration::from_millis(10);

/// How `cm` ended, what it said and what it said went wrong.
async fn cm(daemon: &TestDaemon, project: &TempDir, args: &[&str]) -> (i32, String, String) {
    let mut command = daemon.cm(project.path());
    command.args(args);
    let ended = output(command).await;
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    (
        ended.status.code().unwrap(),
        text(&ended.stdout),
        text(&ended.stderr),
    )
}

async fn view(client: &Client, name: &str) -> InstanceView {
    let account = InstanceTarget {
        instance: name.into(),
    };
    client.call::<method::InstanceGet>(account).await.unwrap()
}

fn has(account: &Instance) -> (bool, bool) {
    (account.has_claude, account.has_codex)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_new_account_has_what_it_is_made_with_and_claude_when_nobody_says() {
    let (daemon, project) = TestDaemon::with_account(STEP).await;
    let client = daemon.client().await;
    for (name, with, expected, use_it) in [
        ("Old", &[] as &[&str], (true, false), "`claude2`"),
        ("Same", &["claude"], (true, false), "`claude3`"),
        ("Alone", &["codex"], (false, true), "`codex4`"),
        (
            "Both",
            &["codex", "claude"],
            (true, true),
            "`claude5` or `codex5`",
        ),
    ] {
        let mut args = vec!["create", name, "--proxy", "fake"];
        args.extend(with.iter().flat_map(|provider| ["--with", *provider]));
        let (status, said, wrong) = cm(&daemon, &project, &args).await;
        assert_eq!(status, 0, "{wrong}");
        assert_eq!(said, format!("Created {name}. Use it with {use_it}.\n"));
        assert_eq!(has(&view(&client, name).await.instance), expected, "{name}");
    }
    let unknown = ["create", "New", "--proxy", "fake", "--with", "other"];
    let (status, _, wrong) = cm(&daemon, &project, &unknown).await;
    assert_eq!(status, 2);
    assert!(
        wrong.contains("[possible values: claude, codex]"),
        "{wrong}"
    );
    daemon.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_is_added_is_installed_now_or_at_the_next_start_and_says_how_to_sign_in() {
    let (daemon, project) = TestDaemon::with_account(STEP).await;
    let client = daemon.client().await;
    let sign_in = "If it isn't signed in yet, run `cm codex 1`, or sign in from the app.\n";
    let add = ["edit", "Test", "--add", "codex"];
    let (status, said, wrong) = cm(&daemon, &project, &add).await;
    assert_eq!(status, 0, "{wrong}");
    let later = "It will be installed the next time the account starts.";
    assert_eq!(said, format!("Added Codex to Test.\n{later}\n{sign_in}"));
    assert_eq!(has(&view(&client, "Test").await.instance), (true, true));

    let (status, said, _) = cm(&daemon, &project, &add).await;
    assert_eq!(status, 0);
    assert_eq!(said, format!("Test already has Codex.\n{sign_in}"));

    daemon.add_account("Up", false, project.path()).await;
    assert_eq!(cm(&daemon, &project, &["start", "Up"]).await.0, 0);
    // What else is changed is changed as well.
    let both = ["edit", "Up", "--add", "codex", "--name", "Lab"];
    let (status, said, wrong) = cm(&daemon, &project, &both).await;
    assert_eq!(status, 0, "{wrong}");
    let now = "Added Codex to Up.\nIt's being installed in the account now.\n";
    assert!(said.starts_with(now), "{said}");
    assert!(said.ends_with("Updated Lab.\n"), "{said}");
    assert_eq!(has(&view(&client, "Lab").await.instance), (true, true));
    daemon.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_removal_asks_first_and_leaves_everything_when_the_answer_is_no() {
    let (daemon, project) = TestDaemon::with_codex(STEP).await;
    let client = daemon.client().await;
    let remove = ["edit", "Test", "--remove", "codex"];
    let mut asked = Terminal::run(&daemon, project.path(), &remove);
    asked.wait_for("Type codex1 to confirm: ").await;
    let question = asked.text();
    for told in [
        "Remove Codex from Test?",
        "stay in the account, and are back when you add it again.",
        "To delete them too, remove Codex in the app instead.",
        "Any open Codex conversations end first.",
        "The account starts first, then the removal begins.",
    ] {
        assert!(question.contains(told), "{told}: {question}");
    }
    asked.send(b"claude1\n");
    let (status, said) = asked.finish().await;
    assert_eq!(status, 125);
    assert!(said.contains("Type codex1 exactly to confirm."), "{said}");
    assert_eq!(has(&view(&client, "Test").await.instance), (true, true));

    let mut asked = Terminal::run(&daemon, project.path(), &remove);
    asked.wait_for("Type codex1 to confirm: ").await;
    asked.send(b"codex1\n");
    let (status, said) = asked.finish().await;
    assert_eq!(status, 0, "{said}");
    assert!(said.contains("Removed Codex from Test."), "{said}");
    assert!(said.contains("`cm edit 1 --add codex`"), "{said}");
    assert_eq!(has(&view(&client, "Test").await.instance), (true, false));
    daemon.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_removal_asks_nobody_with_its_command_given_and_does_nothing_without_a_terminal() {
    let (daemon, project) = TestDaemon::with_codex(STEP).await;
    let client = daemon.client().await;
    let remove = ["edit", "Test", "--remove", "claude"];
    let (status, said, wrong) = cm(&daemon, &project, &remove).await;
    assert_eq!((status, said.as_str()), (125, ""));
    assert!(wrong.contains("add --confirm claude1."), "{wrong}");
    // The account's other command is not the one that goes.
    let other = [&remove[..], &["--confirm", "codex1"]].concat();
    let (status, _, wrong) = cm(&daemon, &project, &other).await;
    assert_eq!(status, 125);
    assert!(wrong.contains("The confirmation didn't match"), "{wrong}");
    assert_eq!(has(&view(&client, "Test").await.instance), (true, true));

    let sure = [&remove[..], &["--confirm", "claude1"]].concat();
    let (status, said, wrong) = cm(&daemon, &project, &sure).await;
    assert_eq!(status, 0, "{wrong}");
    assert_eq!(
        said,
        "Removed Claude from Test.\nIts conversations, sign-in, settings, and skills are still in \
         the account. To bring it back, run `cm edit 1 --add claude`.\n"
    );
    assert_eq!(has(&view(&client, "Test").await.instance), (false, true));

    // It is the only one now, and what is gone cannot go again: nobody is asked about either.
    let last = ["edit", "Test", "--remove", "codex"];
    let (status, _, wrong) = cm(&daemon, &project, &last).await;
    assert_eq!(status, 125);
    assert!(wrong.contains("This account has only Codex"), "{wrong}");
    let (status, _, wrong) = cm(&daemon, &project, &remove).await;
    assert_eq!(status, 125);
    assert!(
        wrong.contains("This account doesn't have Claude"),
        "{wrong}"
    );
    daemon.stop().await;
}
