//! A conversation whose tools did not get ready in time (`mcp::session`): a person's opens
//! without them and says so, until it is closed and opened again; one of the crew's does not
//! open, nor does it go on without them.

use std::time::Duration;

use cm_daemon::testing::{ProbeLaunch, ToolsStanding, tools_stand};
use cm_proto::chat::{ChatAction, ChatCommand, ChatStarted, PermissionModeId};
use cm_proto::{ChatHost, ChatHostRoleState, ChatHostTarget, ErrorCode, method};
use serde_json::json;

use crate::record_gone_served::args_of;
use crate::served::{Served, eventually};
use crate::support::{NEXT, Run, SESSION, commands_until, file_until, hello};

fn stand(run: &Run, host: &ChatHost, standing: ToolsStanding) {
    tools_stand(run.daemon.paths.data_dir(), host.instance, standing).unwrap();
}

impl Served {
    async fn lacks_tools(&self, started: &ChatStarted) -> bool {
        let chat = serde_json::from_value(json!({"chat": started.chat})).unwrap();
        let desktop = self.app.call::<method::ChatDesktopGet>(chat).await.unwrap();
        desktop.lacks_tools
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_that_opened_without_its_tools_says_so_until_it_is_closed_and_opened_again() {
    let served = Served::start().await;
    let account = served.run.host().await;
    stand(&served.run, &account, ToolsStanding::Late);
    let (host, started) = served.start_chat(json!({})).await;
    let session = started.chat.session.clone();
    served.hello(&host, 1, &session).await;
    assert!(served.lacks_tools(&started).await);

    // As the app closes its tab, and the person opens it from the list.
    let tab = ChatHostTarget { host };
    served.app.call::<method::ChatHostEnd>(tab).await.unwrap();
    stand(&served.run, &account, ToolsStanding::Ready);
    let resume = json!({"resume": {"session": session, "isFork": false}});
    let (host, started) = served.start_chat(resume).await;
    served.hello(&host, 2, &session).await;
    let args = args_of(&served, 2).await;
    assert!(args.ends_with(&["--resume".into(), session]), "{args:?}");
    assert!(!served.lacks_tools(&started).await);
    served.stop().await;
}

/// Why the terminal of `host` has no program.
async fn failure(run: &Run, host: &ChatHost) -> Option<cm_proto::ApiError> {
    let hosts = run.hosts().await;
    let found = hosts.into_iter().find(|listed| listed.id == host.id)?;
    match found.terminal?.state {
        ChatHostRoleState::Failed { error } => Some(error),
        _ => None,
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_of_the_crews_neither_opens_nor_goes_on_without_its_tools() {
    let run = Run::start().await;
    let host = run.host().await;
    stand(&run, &host, ToolsStanding::Late);
    let bound = Some(Duration::from_secs(90));
    let launch = ProbeLaunch::New(NEXT.into());
    let refused = run
        .chat_with(&host.id, launch, |setup| setup.lead = bound)
        .await;
    eventually(|| async { refused.status().ended.is_some() }).await;
    let error = failure(&run, &host).await.unwrap();
    assert_eq!(error.code, ErrorCode::Busy);
    assert_eq!(error.param("reason"), Some("tools_not_ready"));
    assert!(!run.ctl_file("claude-1.args").exists());

    // One that ran and has to start again.
    let host = run.host().await;
    stand(&run, &host, ToolsStanding::Ready);
    let launch = ProbeLaunch::New(SESSION.into());
    let probe = run
        .chat_with(&host.id, launch, |setup| setup.lead = bound)
        .await;
    file_until(&run.ctl_file("claude-1.args"), |bytes| !bytes.is_empty()).await;
    run.say(&host.id, &[hello(SESSION)]);
    let bridge = run.bridge(&host.id);
    commands_until(&bridge, |command| command["type"] == "read_modes").await;
    stand(&run, &host, ToolsStanding::Late);
    let switch = ChatCommand {
        chat: probe.status().chat,
        key: "full".into(),
        action: ChatAction::SetMode {
            mode: PermissionModeId::Bypass,
            confirm_dangerous: true,
        },
        viewer: None,
    };
    probe.command(switch, Vec::new()).await.unwrap();
    eventually(|| async { probe.status().ended.is_some() }).await;
    let error = failure(&run, &host).await.unwrap();
    assert_eq!(error.param("reason"), Some("tools_not_ready"));
    assert!(!run.ctl_file("claude-2.args").exists());
    run.stop().await;
}
