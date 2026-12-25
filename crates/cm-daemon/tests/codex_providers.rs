//! Giving an account Codex and taking it out again, against an in-process daemon: while its
//! Linux runs and while it is off, with and without what the person keeps there, and when it is
//! refused or fails.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use cm_client::EventStream;
use cm_daemon::Endpoints;
use cm_daemon::auth::fake::FakeAccountServer;
use cm_daemon::testing::{self, CodexTroubles};
use cm_instance::CodexError;
use cm_model::Provider;
use cm_proto::{
    AddProvider, ApiError, ChatHost, ChatHostEndedBy, ChatHostQuery, ChatHostState, CodexSetup,
    CodexSignIn, CodexSignInWay, ErrorCode, Event, InstanceState, NewCrewProject, method,
};
use common::codex::{Work, hear, signed_in, start, status, stop, until_installed, view, window};
use common::real::{RealDaemon, exit_ip_service};
use common::{canonical, eventually, membership, next_event, project_dir, share};

const ZOE: &str = "zoe@example.com";

/// Every window hears that the account has Codex now, or has none any more.
async fn told(events: &mut EventStream, has_codex: bool) {
    let is_it = |event: &Event| matches!(event, Event::InstanceChanged(view) if view.instance.has_codex == has_codex);
    next_event(events, is_it).await;
}

async fn state(work: &Work) -> InstanceState {
    status(&work.window, work.id).await.state
}

/// How many accounts the database holds anything of their Codex for.
fn accounts_saved(work: &Work) -> i64 {
    let database = rusqlite::Connection::open(work.daemon.paths.state_db()).unwrap();
    let count = "SELECT count(*) FROM codex_accounts";
    database.query_row(count, [], |row| row.get(0)).unwrap()
}

#[tokio::test]
async fn linux_that_runs_gets_it_at_once_and_one_that_is_off_at_its_next_start() {
    for is_running in [true, false] {
        let work = Work::without_codex().await;
        if is_running {
            start(&work.window, work.id).await;
        }
        let before = state(&work).await;
        let mut events = work.window.subscribe(None).await.unwrap();
        let added = work.add_codex().await.unwrap();
        assert!(added.instance.has_claude && added.instance.has_codex);
        assert_eq!(added.status.codex.unwrap().version, None);
        told(&mut events, true).await;
        assert_eq!(state(&work).await, before, "that starts nothing");
        if !is_running {
            start(&work.window, work.id).await;
        }
        until_installed(&work.window, work.id).await;
        // What it has already is not added twice.
        let same = work.add_codex().await.unwrap();
        assert_eq!(same.instance, added.instance);
        assert_eq!(same.status.codex.unwrap().setup, CodexSetup::Ready);
        work.daemon.stop().await;
    }
}

#[tokio::test]
async fn one_that_could_not_be_installed_is_tried_again_by_adding_it_again() {
    let work = Work::new().await;
    let data = work.daemon.paths.data_dir().to_path_buf();
    let no_room = CodexError::NotInstalled("no room".into());
    testing::break_codex(&data, work.id, Some(no_room)).unwrap();
    start(&work.window, work.id).await;
    work.until(|codex| {
        matches!(&codex.setup, CodexSetup::Failed { error }
            if error.code == ErrorCode::CodexNotInstalled)
    })
    .await;
    testing::break_codex(&data, work.id, None).unwrap();
    work.add_codex().await.unwrap();
    until_installed(&work.window, work.id).await;
    work.daemon.stop().await;
}

#[tokio::test]
async fn taking_it_out_starts_linux_and_the_persons_records_stay_unless_they_go_too() {
    let work = Work::signed_in(ZOE).await;
    let data = work.daemon.paths.data_dir().to_path_buf();
    eventually(|| async { work.saved().is_some() }).await;
    stop(&work.window, work.id).await;
    let mut events = work.window.subscribe(None).await.unwrap();
    let left = work.remove_codex(false).await.unwrap();
    assert!(left.instance.has_claude && !left.instance.has_codex);
    assert_eq!(left.status.codex, None);
    assert_eq!(left.status.state, InstanceState::Running);
    told(&mut events, false).await;
    assert_eq!(testing::has_codex(&data, work.id), Some(false));
    assert_eq!(accounts_saved(&work), 0);
    let gone = work.remove_codex(false).await.unwrap_err();
    assert_eq!(gone.code, ErrorCode::ProviderMissing);

    // `~/.codex` is there still for when it comes back.
    work.add_codex().await.unwrap();
    work.until(|codex| codex.sign_in == signed_in(ZOE)).await;
    work.remove_codex(true).await.unwrap();
    assert_eq!(accounts_saved(&work), 0);
    let again = work.add_codex().await.unwrap().status.codex.unwrap();
    assert_eq!((again.version, again.sign_in), (None, CodexSignIn::Unread));
    work.until(|codex| codex.sign_in == CodexSignIn::SignedOut)
        .await;
    work.daemon.stop().await;
}

/// The person closed the settings while Linux started for it, and asked again.
#[tokio::test]
async fn asked_for_twice_at_once_the_records_go_when_one_of_the_two_says_so() {
    for goes_first in [false, true] {
        let work = Work::signed_in(ZOE).await;
        stop(&work.window, work.id).await;
        let (first, second) = tokio::join!(
            work.remove_codex(goes_first),
            work.remove_codex(!goes_first)
        );
        assert!(!first.unwrap().instance.has_codex);
        assert!(!second.unwrap().instance.has_codex);
        work.add_codex().await.unwrap();
        work.until(|codex| codex.sign_in == CodexSignIn::SignedOut)
            .await;
        work.daemon.stop().await;
    }
}

#[tokio::test]
async fn a_removal_that_fails_leaves_it_in_use_and_is_done_by_asking_again() {
    let work = Work::signed_in(ZOE).await;
    let data = work.daemon.paths.data_dir().to_path_buf();
    work.guest().trouble(CodexTroubles {
        cannot_be_removed: true,
        ..CodexTroubles::default()
    });
    let error = work.remove_codex(true).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::CodexNotRemoved);
    assert_eq!(error.param("detail"), Some("a test keeps it there"));
    assert_eq!(error.param("account"), Some("claude1"));
    let kept = view(&work.window, work.id).await;
    assert!(kept.instance.has_codex);
    let ready = testing::codex_ready(&data, work.id).await.unwrap();
    ready.unwrap();
    assert_eq!(work.codex().await.sign_in, signed_in(ZOE));

    work.guest().trouble(CodexTroubles::default());
    let left = work.remove_codex(true).await.unwrap();
    assert!(!left.instance.has_codex);
    assert_eq!(left.status.codex, None);
    work.daemon.stop().await;
}

#[tokio::test]
async fn an_account_that_cannot_start_keeps_it_and_says_why() {
    let work = Work::new().await;
    let no_way = ApiError::new(ErrorCode::ProxyUnreachable, "no way out");
    testing::refuse_starts(work.daemon.paths.data_dir(), work.id, no_way.clone()).unwrap();
    let error = work.remove_codex(false).await.unwrap_err();
    assert_eq!(error.code, no_way.code);
    let kept = view(&work.window, work.id).await;
    assert!(kept.instance.has_codex && kept.status.codex.is_some());
    work.daemon.stop().await;
}

#[tokio::test]
async fn a_sign_in_under_way_goes_with_it() {
    let work = Work::new().await;
    work.await_person(CodexSignInWay::DeviceCode).await;
    work.remove_codex(false).await.unwrap();
    let again = work.add_codex().await.unwrap().status.codex.unwrap();
    assert_eq!(again.signing_in, None);
    until_installed(&work.window, work.id).await;
    assert_eq!(work.codex().await.signing_in, None);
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
        let (host, mut relay) = work.talk(&folder).await;
        hear(&mut relay, "turn/started").await;
        let refused = work.remove_codex(deletes_records).await.unwrap_err();
        assert_eq!(refused.code, ErrorCode::InvalidRequest);
        assert_eq!(refused.param("reason"), Some("conversations_running"));

        relay.control().send_input("\n".into()).await.unwrap();
        hear(&mut relay, "turn/completed").await;
        work.remove_codex(deletes_records).await.unwrap();
        let left = hosts(&work).await;
        if deletes_records {
            assert!(left.is_empty(), "what went on before is gone too");
        } else {
            let ended_by = ChatHostEndedBy::Exited;
            assert_eq!(left[0].id, host);
            assert_eq!(left[0].state, ChatHostState::Ended { ended_by });
        }
        work.add_codex().await.unwrap();
        until_installed(&work.window, work.id).await;
    }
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
        "UPDATE crew_members SET provider = 'codex' WHERE id = '{card}';
         INSERT INTO crew_goals (id, project_id, title, folder, state, created_at, updated_at)
           VALUES ('oaaaaa', '{project}', 'Ship', '/repo', 'idle', 0, 0);
         INSERT INTO crew_tasks (id, goal_id, project_id, title, member_id, member_name, worker,
           worker_name, state, rank, workspace, created_at, since)
           VALUES ('taaaaa', 'oaaaaa', '{project}', 'Write', '{card}', 'Work',
             'account:{}', 'Work', 'stopped', 0, 'own', 0, 0);",
        work.id
    ));
    let refused = work.remove_codex(false).await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::InvalidRequest);
    assert_eq!(refused.param("reason"), Some("crew_member"));
    assert_eq!(state(&work).await, InstanceState::Stopped);

    run("UPDATE crew_tasks SET state = 'closed'");
    let left = work.remove_codex(false).await.unwrap();
    assert!(!left.instance.has_codex);
    work.daemon.stop().await;
}

/// The company lists the seat its Claude is signed in to, which keeps nobody from Codex.
#[tokio::test]
async fn an_account_the_company_manages_gets_it_too() {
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
    let asked = AddProvider {
        instance: id.to_string(),
        provider: Provider::Codex,
    };
    let added = window.call::<method::InstanceAddProvider>(asked).await;
    let added = added.unwrap();
    assert!(added.managed && added.instance.has_codex);
    until_installed(&window, id).await;
    daemon.stop().await;
}
