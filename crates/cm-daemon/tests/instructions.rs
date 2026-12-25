#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use cm_proto::method;
use cm_proto::{ErrorCode, InstanceState, InstanceTarget, SetClaudeInstructions, StartInstance};
use common::{TestDaemon, ready_instance};

fn target(instance: &str) -> InstanceTarget {
    InstanceTarget {
        instance: instance.into(),
    }
}

fn change(instance: &str) -> SetClaudeInstructions {
    SetClaudeInstructions {
        instance: instance.into(),
        content: "# Rules\n".into(),
        revision: None,
    }
}

#[tokio::test]
async fn claude_md_needs_a_running_linux_and_never_starts_it() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let view = ready_instance(&client, "Notes").await;
    let name = view.instance.id.to_string();

    let read = client
        .call::<method::InstructionsGet>(target(&name))
        .await
        .unwrap_err();
    let save = client
        .call::<method::InstructionsSet>(change(&name))
        .await
        .unwrap_err();
    for error in [read, save] {
        assert_eq!(error.code, ErrorCode::InstanceNotRunning);
        assert_eq!(
            error.param("account"),
            Some(view.instance.command().as_str())
        );
    }
    let status = client
        .call::<method::InstanceGet>(target(&name))
        .await
        .unwrap()
        .status;
    assert_eq!(status.state, InstanceState::Stopped);
}

#[tokio::test]
async fn claude_md_of_an_unknown_account_is_not_found() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let error = client
        .call::<method::InstructionsGet>(target("nobody"))
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::NotFound);
    let error = client
        .call::<method::InstructionsSet>(change("nobody"))
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::NotFound);
}

#[tokio::test]
async fn a_running_account_reaches_its_runtime() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let name = ready_instance(&client, "Running")
        .await
        .instance
        .id
        .to_string();
    let status = client
        .call::<method::InstanceStart>(StartInstance {
            instance: name.clone(),
            wait: true,
        })
        .await
        .unwrap();
    assert_eq!(status.state, InstanceState::Running);
    // The simulated runtime has no Linux files; a real one answers with the file.
    let error = client
        .call::<method::InstructionsGet>(target(&name))
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::GuestUnreachable);
}
