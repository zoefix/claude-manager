//! Taking Claude out of an account and giving it back, against an in-process daemon: while its
//! Linux runs and while it is off, with and without what the person keeps, and when it is refused
//! or fails. What happens in Linux is tested in cm-instance (`lifecycle/without_claude`).
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use std::path::{Path, PathBuf};
use std::time::Duration;

use cm_client::{EventStream, SessionEvent, attach};
use cm_daemon::auth::fake::FakeAccountServer;
use cm_daemon::{Endpoints, testing};
use cm_instance::{CliLogin, PlaceSignIn, SignIns};
use cm_model::Provider;
use cm_proto::{
    AddProvider, ApiError, AttachParams, ChatHost, ChatHostEndedBy, ChatHostQuery, ChatHostState,
    ClaudeEngineStanding, ErrorCode, Event, InstancePatch, InstanceState, NewCrewProject, Program,
    RemoveProvider, RenameConversation, SetupState, TerminalEnv, UpdateInstance, method,
};
use common::codex::{
    Work, at_home_in, hear, start, status, stop, target, until_installed, view, window,
};
use common::real::{RealDaemon, exit_ip_service};
use common::{WAIT, canonical, eventually, membership, next_event, project_dir, share};
use serde_json::json;
use tempfile::TempDir;

/// A conversation only the account sees, and one in a folder it shares with this computer.
const OWN: &str = "0b7c6f2e-8d1a-4c3b-9e5f-1a2b3c4d5e6f";
const SHARED: &str = "1c8d7a3f-9e2b-4d4c-8f60-2b3c4d5e6f70";

/// Every window hears that the account has Claude now, or has none any more.
async fn told(events: &mut EventStream, has_claude: bool) {
    let is_it = |event: &Event| matches!(event, Event::InstanceChanged(view) if view.instance.has_claude == has_claude);
    next_event(events, is_it).await;
}

async fn state(work: &Work) -> InstanceState {
    status(&work.window, work.id).await.state
}

/// Setup is through, and Linux holds Claude Code or does not.
async fn until_set_up(work: &Work, has_claude_code: bool) {
    let data = work.daemon.paths.data_dir();
    eventually(|| async {
        status(&work.window, work.id).await.setup == Some(SetupState::Done)
            && testing::has_claude_code(data, work.id) == Some(has_claude_code)
    })
    .await;
}

/// How its Claude Code is signed in, as Linux says now.
async fn signed_in(work: &Work) -> ClaudeEngineStanding {
    let engines = work.ask::<method::EngineRefresh>().await;
    engines.unwrap().cli.state
}

/// The account `Work`, which has both, and a conversation of each kind with its Claude, which
/// the person gave titles.
struct Records {
    work: Work,
    own: PathBuf,
    shared: PathBuf,
    _folder: TempDir,
}

impl Records {
    async fn new() -> Self {
        let work = Work::on(at_home_in(TempDir::new().unwrap()).await).await;
        let folder = project_dir();
        share(&work.window, folder.path(), work.id).await;
        let sync = UpdateInstance {
            id: work.id,
            patch: InstancePatch {
                sync_host_sessions: Some(true),
                ..InstancePatch::default()
            },
        };
        let synced = work.window.call::<method::InstanceUpdate>(sync).await;
        synced.unwrap();
        let project = canonical(folder.path()).to_str().unwrap().to_owned();
        let private = work.daemon.paths.instance_dir(work.id);
        let library = work.daemon.home().join(".claude").join("projects");
        let own = transcript(&private.join("conversations"), "/home/zoe/notes", OWN);
        let shared = transcript(&library, &project, SHARED);
        for session in [OWN, SHARED] {
            let title = RenameConversation {
                instance: work.id.to_string(),
                session: session.into(),
                title: Some("Mine".into()),
            };
            let titled = work.window.call::<method::ConversationsRename>(title).await;
            titled.unwrap();
        }
        Self {
            work,
            own,
            shared,
            _folder: folder,
        }
    }

    async fn listed(&self) -> Vec<String> {
        let index = self.work.ask::<method::ConversationsIndex>().await.unwrap();
        let listed = index.conversations.into_iter().map(|it| it.session);
        sorted(listed.collect())
    }

    async fn titled(&self) -> Vec<String> {
        let labels = self.work.ask::<method::ConversationsLabels>().await;
        let titled = labels.unwrap().labels.into_iter().map(|it| it.session);
        sorted(titled.collect())
    }
}

fn sorted(mut sessions: Vec<String>) -> Vec<String> {
    sessions.sort();
    sessions
}

/// A conversation of one message in `cwd`, kept under `projects`.
fn transcript(projects: &Path, cwd: &str, session: &str) -> PathBuf {
    let folder = projects.join(cm_conversations::project_key(cwd));
    std::fs::create_dir_all(&folder).unwrap();
    let message = json!({
        "type": "user", "cwd": cwd, "timestamp": "2026-11-17T08:00:00.000Z",
        "message": { "role": "user", "content": "Fix the login page" },
    });
    let path = folder.join(format!("{session}.jsonl"));
    std::fs::write(&path, format!("{message}\n")).unwrap();
    path
}

#[tokio::test]
async fn linux_that_runs_gets_it_at_once_and_one_that_is_off_at_its_next_start() {
    for is_running in [true, false] {
        let work = Work::with_only(Provider::Codex).await;
        if is_running {
            start(&work.window, work.id).await;
            until_set_up(&work, false).await;
        }
        let before = state(&work).await;
        let mut events = work.window.subscribe(None).await.unwrap();
        let added = work.add(Provider::Claude).await.unwrap();
        assert!(added.instance.has_claude && added.instance.has_codex);
        told(&mut events, true).await;
        assert_eq!(state(&work).await, before, "that starts nothing");
        if !is_running {
            start(&work.window, work.id).await;
        }
        until_set_up(&work, true).await;
        // What it has already is not added twice.
        let same = work.add(Provider::Claude).await.unwrap();
        assert_eq!(same.instance, added.instance);
        assert_eq!(same.status.setup, Some(SetupState::Done));
        work.daemon.stop().await;
    }
}

#[tokio::test]
async fn one_that_could_not_be_installed_is_tried_again_by_adding_it_again() {
    let (daemon, _client, ids) = RealDaemon::with_ready_accounts(&["Work"]).await;
    let id = ids[0];
    let window = window(&daemon.daemon).await;
    daemon.hypervisor.os.lock().unwrap().package_failures = 1;
    start(&window, id).await;
    let is_failed = |setup| matches!(setup, Some(SetupState::Failed { .. }));
    eventually(|| async { is_failed(status(&window, id).await.setup) }).await;
    let again = AddProvider {
        instance: id.to_string(),
        provider: Provider::Claude,
    };
    let again = window.call::<method::InstanceAddProvider>(again).await;
    again.unwrap();
    eventually(|| async { status(&window, id).await.setup == Some(SetupState::Done) }).await;
    daemon.stop().await;
}

#[tokio::test]
async fn taking_it_out_starts_linux_and_the_persons_records_stay_unless_they_go_too() {
    let records = Records::new().await;
    let work = &records.work;
    start(&work.window, work.id).await;
    until_set_up(work, true).await;
    let cli = PlaceSignIn {
        login: CliLogin::Stored,
        email: Some("zoe@example.com".into()),
        has_ended: false,
        organization: None,
    };
    let zoe = SignIns {
        cli,
        ..SignIns::default()
    };
    testing::sign_ins(work.daemon.paths.data_dir(), work.id, zoe).unwrap();
    assert_eq!(signed_in(work).await, ClaudeEngineStanding::Ready);
    stop(&work.window, work.id).await;
    assert_eq!(records.listed().await, [OWN, SHARED]);

    let mut events = work.window.subscribe(None).await.unwrap();
    let left = work.remove(Provider::Claude, false).await.unwrap();
    assert!(!left.instance.has_claude && left.instance.has_codex);
    assert_eq!(left.status.state, InstanceState::Running);
    assert_eq!(left.status.engines, None);
    told(&mut events, false).await;
    until_set_up(work, false).await;
    assert!(records.listed().await.is_empty());
    let gone = work.remove(Provider::Claude, false).await.unwrap_err();
    assert_eq!(gone.code, ErrorCode::ProviderMissing);

    // All of it is there still for when it comes back.
    work.add(Provider::Claude).await.unwrap();
    until_set_up(work, true).await;
    assert_eq!(records.listed().await, [OWN, SHARED]);
    assert_eq!(records.titled().await, [OWN, SHARED]);
    assert_eq!(signed_in(work).await, ClaudeEngineStanding::Ready);

    work.remove(Provider::Claude, true).await.unwrap();
    assert!(!records.own.exists());
    assert!(records.shared.is_file(), "others see it in the folder too");
    assert_eq!(records.titled().await, [SHARED]);
    work.add(Provider::Claude).await.unwrap();
    until_set_up(work, true).await;
    assert_eq!(records.listed().await, [SHARED]);
    assert_eq!(signed_in(work).await, ClaudeEngineStanding::SignedOut);
    records.work.daemon.stop().await;
}

/// The person closed the settings while Linux started for it, and asked again.
#[tokio::test]
async fn asked_for_twice_at_once_the_records_go_when_one_of_the_two_says_so() {
    for goes_first in [false, true] {
        let records = Records::new().await;
        let work = &records.work;
        let (first, second) = tokio::join!(
            work.remove(Provider::Claude, goes_first),
            work.remove(Provider::Claude, !goes_first)
        );
        assert!(!first.unwrap().instance.has_claude);
        assert!(!second.unwrap().instance.has_claude);
        assert!(!records.own.exists() && records.shared.is_file());
        records.work.daemon.stop().await;
    }
}

/// In two windows, each of which still showed both.
#[tokio::test]
async fn of_both_taken_out_at_once_one_stays() {
    let work = Work::new().await;
    let (claude, codex) = tokio::join!(
        work.remove(Provider::Claude, false),
        work.remove(Provider::Codex, false)
    );
    let refused: Vec<_> = [claude, codex]
        .into_iter()
        .filter_map(Result::err)
        .collect();
    let reasons: Vec<_> = refused.iter().map(|error| error.param("reason")).collect();
    assert_eq!(reasons, [Some("only_provider")], "{refused:?}");
    let left = view(&work.window, work.id).await.instance;
    assert_ne!(left.has_claude, left.has_codex);
    work.daemon.stop().await;
}

#[tokio::test]
async fn a_removal_that_fails_leaves_it_in_use_and_is_done_by_asking_again() {
    let work = Work::new().await;
    let data = work.daemon.paths.data_dir().to_path_buf();
    let folder = project_dir();
    share(&work.window, folder.path(), work.id).await;
    testing::keep_claude(&data, work.id, true).unwrap();
    let error = work.remove(Provider::Claude, true).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::ClaudeNotRemoved);
    assert_eq!(error.param("detail"), Some("a test keeps it there"));
    assert_eq!(error.param("account"), Some("claude1"));
    let kept = view(&work.window, work.id).await;
    assert!(kept.instance.has_claude);
    assert_eq!(runs_claude(&work, folder.path()).await, Ok(()));

    testing::keep_claude(&data, work.id, false).unwrap();
    let left = work.remove(Provider::Claude, true).await.unwrap();
    assert!(!left.instance.has_claude);
    let refused = runs_claude(&work, folder.path()).await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::ProviderMissing);
    work.daemon.stop().await;
}

/// Whether `claude` runs in a terminal of the account.
async fn runs_claude(work: &Work, folder: &Path) -> Result<(), ApiError> {
    let params = AttachParams {
        instance: work.id.to_string(),
        program: Program::Claude {
            args: vec!["--version".into()],
        },
        cwd: folder.to_str().unwrap().into(),
        tty: None,
        env: TerminalEnv::default(),
        origin: "test".into(),
        clipboard: false,
        sub_session: false,
    };
    let mut session = attach(&work.daemon.options(), params).await?;
    loop {
        let event = tokio::time::timeout(WAIT, session.next_event()).await;
        match event.unwrap().unwrap() {
            SessionEvent::Exit(_) => return Ok(()),
            SessionEvent::Failed(error) => return Err(error),
            _ => {}
        }
    }
}

#[tokio::test]
async fn an_account_that_cannot_start_keeps_it_and_says_why() {
    let work = Work::new().await;
    let no_way = ApiError::new(ErrorCode::ProxyUnreachable, "no way out");
    testing::refuse_starts(work.daemon.paths.data_dir(), work.id, no_way.clone()).unwrap();
    let error = work.remove(Provider::Claude, false).await.unwrap_err();
    assert_eq!(error.code, no_way.code);
    assert!(view(&work.window, work.id).await.instance.has_claude);
    work.daemon.stop().await;
}

async fn hosts(work: &Work) -> Vec<ChatHost> {
    let all = ChatHostQuery::default();
    let hosts = work.window.call::<method::ChatHostList>(all).await;
    hosts.unwrap()
}

#[tokio::test]
async fn a_conversation_at_work_keeps_it_and_one_that_is_only_open_ends_with_it() {
    let work = Work::new().await;
    start(&work.window, work.id).await;
    let folder = project_dir();
    share(&work.window, folder.path(), work.id).await;
    for deletes_records in [false, true] {
        let (host, mut relay) = work.talk_with(Provider::Claude, &folder).await;
        hear(&mut relay, "turn_start").await;
        let refused = work.remove(Provider::Claude, deletes_records).await;
        let refused = refused.unwrap_err();
        assert_eq!(refused.code, ErrorCode::InvalidRequest);
        assert_eq!(refused.param("reason"), Some("conversations_running"));

        relay.control().send_input("\n".into()).await.unwrap();
        hear(&mut relay, "turn_end").await;
        let removed = work.remove(Provider::Claude, deletes_records).await;
        removed.unwrap();
        let left = hosts(&work).await;
        if deletes_records {
            assert!(left.is_empty(), "what went on before is gone too");
        } else {
            let ended_by = ChatHostEndedBy::Exited;
            assert_eq!(left[0].id, host);
            assert_eq!(left[0].state, ChatHostState::Ended { ended_by });
        }
        work.add(Provider::Claude).await.unwrap();
        until_set_up(&work, true).await;
    }
    work.daemon.stop().await;
}

/// One with the account's Codex goes on whatever happens to its Claude.
#[tokio::test]
async fn a_conversation_with_codex_is_not_asked_about() {
    let work = Work::new().await;
    start(&work.window, work.id).await;
    until_installed(&work.window, work.id).await;
    let folder = project_dir();
    share(&work.window, folder.path(), work.id).await;
    let (_, mut relay) = work.talk(&folder).await;
    hear(&mut relay, "turn/started").await;
    work.remove(Provider::Claude, true).await.unwrap();
    relay.control().send_input("\n".into()).await.unwrap();
    hear(&mut relay, "turn/completed").await;
    assert_eq!(hosts(&work).await[0].state, ChatHostState::Live);
    work.daemon.stop().await;
}

/// Says what Claude Code has open in the account's Linux: in a terminal, over SSH or in Claude
/// Desktop, which this computer is told by Linux alone.
fn open_in_linux(work: &Work, status: &str) {
    let said = json!({ "pid": 7, "sessionId": OWN, "status": status });
    let open = cm_conversations::registered(said.to_string().as_bytes()).unwrap();
    testing::open_in_linux(work.daemon.paths.data_dir(), work.id, vec![open]).unwrap();
}

#[tokio::test]
async fn what_only_linux_knows_to_be_at_work_keeps_it_too() {
    let work = Work::new().await;
    start(&work.window, work.id).await;
    for status in ["busy", "waiting"] {
        open_in_linux(&work, status);
        let refused = work.remove(Provider::Claude, false).await.unwrap_err();
        assert_eq!(refused.param("reason"), Some("conversations_running"));
    }
    open_in_linux(&work, "idle");
    let left = work.remove(Provider::Claude, false).await.unwrap();
    assert!(!left.instance.has_claude);
    work.daemon.stop().await;
}

/// Nobody can tell what would be cut off.
#[tokio::test]
async fn while_linux_cannot_say_what_is_open_it_stays() {
    let work = Work::new().await;
    start(&work.window, work.id).await;
    let data = work.daemon.paths.data_dir();
    testing::slow_to_say_in_linux(data, work.id, Duration::from_secs(60)).unwrap();
    let unsure = work.remove(Provider::Claude, false).await.unwrap_err();
    assert_eq!(unsure.code, ErrorCode::GuestUnreachable);
    assert!(view(&work.window, work.id).await.instance.has_claude);
    work.daemon.stop().await;
}

/// Its card has a task that is not over: nothing starts to refuse it.
#[tokio::test]
async fn one_whose_card_has_work_stays() {
    let work = Work::new().await;
    let folder = project_dir();
    share(&work.window, folder.path(), work.id).await;
    let new = NewCrewProject {
        name: Some("Editor".into()),
        folders: vec![canonical(folder.path()).to_str().unwrap().into()],
        lead: Some(work.id),
        lead_provider: None,
    };
    let project = work.window.call::<method::CrewCreateProject>(new).await;
    let project = project.unwrap();
    let database = rusqlite::Connection::open(work.daemon.paths.state_db()).unwrap();
    let run = |sql: &str| database.execute_batch(sql).unwrap();
    let (project, card) = (&project.id, &project.members[0].id);
    run(&format!(
        "INSERT INTO crew_goals (id, project_id, title, folder, state, created_at, updated_at)
           VALUES ('oaaaaa', '{project}', 'Ship', '/repo', 'idle', 0, 0);
         INSERT INTO crew_tasks (id, goal_id, project_id, title, member_id, member_name, worker,
           worker_name, state, rank, workspace, created_at, since)
           VALUES ('taaaaa', 'oaaaaa', '{project}', 'Write', '{card}', 'Work',
             'account:{}', 'Work', 'stopped', 0, 'own', 0, 0);",
        work.id
    ));
    let refused = work.remove(Provider::Claude, false).await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::InvalidRequest);
    assert_eq!(refused.param("reason"), Some("crew_member"));
    assert_eq!(state(&work).await, InstanceState::Stopped);

    run("UPDATE crew_tasks SET state = 'closed'");
    let left = work.remove(Provider::Claude, false).await.unwrap();
    assert!(!left.instance.has_claude);
    work.daemon.stop().await;
}

/// The company hears nothing of its use any more, and the proxy stays the company's.
#[tokio::test]
async fn one_the_company_manages_can_go_and_the_proxy_stays_hidden() {
    const SEAT: &str = "seat@example.com";
    let server = FakeAccountServer::start().await;
    server.create_user(membership::EMAIL);
    server.set_monitored_mailboxes(&[SEAT]);
    server.set_monitoring_refresh(1);
    server.set_mailbox_proxy_floor(cm_proto::VERSION);
    let endpoints = Endpoints {
        exit_ip: exit_ip_service(),
        ..membership::endpoints(&server, membership::quick())
    };
    let (daemon, client, ids) = RealDaemon::with_ready_accounts_and(&["Work"], endpoints).await;
    let id = ids[0];
    membership::sign_in(&client, &server, membership::EMAIL).await;
    daemon.hypervisor.os.lock().unwrap().signed_in_email = Some(SEAT.to_owned());
    start(&client, id).await;
    eventually(|| async { view(&client, id).await.managed }).await;
    let window = window(&daemon.daemon).await;
    let codex = AddProvider {
        instance: id.to_string(),
        provider: Provider::Codex,
    };
    let codex = window.call::<method::InstanceAddProvider>(codex).await;
    codex.unwrap();
    until_installed(&window, id).await;
    eventually(|| async { status(&window, id).await.setup == Some(SetupState::Done) }).await;
    let proxy = view(&window, id).await.instance.proxy_id;

    let asked = RemoveProvider {
        instance: id.to_string(),
        provider: Provider::Claude,
        deletes_records: true,
    };
    let left = window.call::<method::InstanceRemoveProvider>(asked).await;
    let left = left.unwrap();
    assert!(!left.instance.has_claude);
    assert!(left.managed && left.proxy_hidden);
    assert_eq!(left.instance.proxy_id, proxy);
    eventually(|| async { !status(&window, id).await.monitored }).await;
    let now = window
        .call::<method::InstanceGet>(target(id))
        .await
        .unwrap();
    assert_eq!((now.status.signed_in_as, now.status.engines), (None, None));
    {
        let os = daemon.hypervisor.os.lock().unwrap();
        assert_eq!(os.signed_in_email, None);
        assert!((os.provisioned, os.provisioned_without_claude) == (false, true));
    }
    daemon.stop().await;
}
