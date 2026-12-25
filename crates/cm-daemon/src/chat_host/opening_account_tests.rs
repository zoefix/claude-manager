//! A held session in a simulated account that does not run: what a person opens starts it, what
//! the daemon takes up again by itself does not.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use cm_model::SessionId;
use cm_proto::{
    ChatHostRole, ClientKind, ErrorCode, InstanceState, Program, SessionKind, TerminalEnv,
};

use super::{HeldStart, Host, start_owned};
use crate::chat::recovery::{self, Breakage};
use crate::chat_host::{TapRole, fixture};
use crate::engines::SessionEngine;
use crate::instance::{InstanceHandle, SessionOpen, fixtures};
use crate::options::Timing;
use crate::runtime::SessionRequest;

/// Longer than a simulated account takes to start.
const PATIENCE: Duration = Duration::from_secs(60);

/// Opens the host's bridge in `account`, and says how it fares once it has started or failed.
async fn opened(host: &Arc<Host>, account: &InstanceHandle, cwd: &Path) -> TapRole {
    let request = SessionRequest {
        program: Program::Shell {
            argv: Some(vec!["cat".to_owned()]),
        },
        cwd: cwd.display().to_string(),
        tty: None,
        env: TerminalEnv::default(),
        is_command_line: false,
        is_team_task: false,
        task_tools: None,
        lead_tools: None,
        task_env: Vec::new(),
        engine: SessionEngine::default(),
    };
    let start = HeldStart {
        handle: account.clone(),
        open: SessionOpen {
            id: SessionId::generate(),
            request,
            kind: SessionKind::Shell,
            client: ClientKind::Gui,
            origin: "Claude Manager".to_owned(),
        },
        clipboard: false,
        sub_session: None,
        record: None,
    };
    let _owned = start_owned(Arc::clone(host), ChatHostRole::Bridge, start).expect("it may start");
    let mut tap = host.tap.subscribe();
    let came = tap.wait_for(|tap| {
        let bridge = tap.bridge.map(|bridge| bridge.state);
        bridge.is_some_and(|state| state != TapRole::Starting)
    });
    let came = tokio::time::timeout(PATIENCE, came).await;
    let told = came.expect("it neither ran nor failed");
    let bridge = told.expect("its host is held").bridge;
    bridge.expect("it is there by then").state
}

#[tokio::test]
async fn only_what_a_person_opens_starts_an_account_that_was_stopped() {
    let dir = tempfile::TempDir::new().unwrap();
    let registry = fixtures::registry(dir.path());
    let account = registry.spawn(fixtures::instance());
    let fixture = fixture::host();
    let host = &fixture.host;
    let _hold = host.hold().unwrap();

    host.set_recovery(Some(recovery::rebuilding(Breakage::BridgeEnded, 1)));
    let refused = TapRole::Failed {
        code: ErrorCode::InstanceNotRunning,
    };
    assert_eq!(opened(host, &account, dir.path()).await, refused);
    assert_eq!(account.status().state, InstanceState::Stopped);

    host.set_recovery(None);
    assert_eq!(opened(host, &account, dir.path()).await, TapRole::Running);
    assert_eq!(account.status().state, InstanceState::Running);
    registry.shutdown_all(Timing::default().stop_timeout).await;
}
