//! Which of Claude and Codex an account has, and the requests about its Codex, against an
//! in-process daemon with the simulated runtime: who may ask, and what an account without Codex,
//! or with Linux stopped, answers.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use cm_client::Client;
use cm_model::Provider;
use cm_proto::method::{self, Unary};
use cm_proto::{
    AddProvider, ApiError, ChatHostQuery, ChatRecord, CodexModels, CodexSignInWay, ErrorCode,
    InstanceTarget, InstanceView, NewChatHost, RemoveProvider, SetClaudeInstructions,
    SignInToCodex,
};
use common::TestDaemon;
use common::codex::{self, Create, window};
use serde_json::json;

/// The account `Work`, with both.
async fn with_both(client: &Client) -> InstanceView {
    let both = json!({"name": "Work", "timezone": "UTC", "hasCodex": true});
    client.call::<Create>(both).await.unwrap()
}

/// The account `Work`, as clients from before Codex make it.
async fn with_claude(client: &Client) -> InstanceView {
    let old = json!({"name": "Work", "timezone": "UTC"});
    client.call::<Create>(old).await.unwrap()
}

fn work() -> InstanceTarget {
    InstanceTarget {
        instance: "Work".into(),
    }
}

fn adding(provider: Provider) -> AddProvider {
    AddProvider {
        instance: "Work".into(),
        provider,
    }
}

fn removing(provider: Provider) -> RemoveProvider {
    RemoveProvider {
        instance: "Work".into(),
        provider,
        deletes_records: false,
    }
}

/// New instructions for the Codex of `instance`.
fn rules(instance: String) -> SetClaudeInstructions {
    SetClaudeInstructions {
        instance,
        content: "# Rules\n".into(),
        revision: None,
    }
}

/// `M`'s name, and why it was refused.
async fn refused<M: Unary>(client: &Client, params: M::Params) -> (&'static str, ApiError) {
    match client.call::<M>(params).await {
        Ok(_) => panic!("{} was carried out", M::NAME),
        Err(error) => (M::NAME, error),
    }
}

/// Every `codex.*` request about `Work`, all of them refused.
async fn codex_refusals(client: &Client) -> Vec<(&'static str, ApiError)> {
    let sign_in = SignInToCodex {
        instance: "Work".into(),
        way: CodexSignInWay::Browser,
    };
    vec![
        refused::<method::CodexSignInStart>(client, sign_in).await,
        refused::<method::CodexOpenSignInPage>(client, work()).await,
        refused::<method::CodexCancelSignIn>(client, work()).await,
        refused::<method::CodexSignOut>(client, work()).await,
        refused::<method::CodexRefresh>(client, work()).await,
        refused::<method::CodexModelsGet>(client, work()).await,
        refused::<method::CodexInstructionsGet>(client, work()).await,
        refused::<method::CodexInstructionsSet>(client, rules("Work".into())).await,
    ]
}

#[tokio::test]
async fn an_account_has_claude_unless_told_otherwise_and_never_neither() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let old = with_claude(&client).await.instance;
    assert!(old.has_claude && !old.has_codex);
    let codex = json!({
        "name": "Codex", "timezone": "UTC", "hasClaude": false, "hasCodex": true,
    });
    let codex = client.call::<Create>(codex).await.unwrap().instance;
    assert!(!codex.has_claude && codex.has_codex);
    let neither = json!({"name": "Neither", "timezone": "UTC", "hasClaude": false});
    let (_, error) = refused::<Create>(&client, neither).await;
    assert_eq!(error.code, ErrorCode::InvalidRequest);
    let accounts = client.call::<method::InstanceList>(()).await.unwrap();
    let kept: Vec<_> = accounts.into_iter().map(|view| view.instance).collect();
    assert_eq!(kept, [old, codex]);
    daemon.stop().await;
}

#[tokio::test]
async fn a_tabs_host_is_for_whom_it_names_and_else_for_whom_the_account_has() {
    let daemon = TestDaemon::start().await;
    let window = window(&daemon).await;
    let mut folders = Vec::new();
    for (name, has_claude, has_codex) in [
        ("Both", true, true),
        ("Plain", true, false),
        ("Lone", false, true),
    ] {
        let new = json!({
            "name": name, "timezone": "UTC", "hasClaude": has_claude, "hasCodex": has_codex,
        });
        let account = window.call::<Create>(new).await.unwrap().instance;
        let folder = common::project_dir();
        common::share(&window, folder.path(), account.id).await;
        folders.push((name, folder));
    }
    let mut made = Vec::new();
    for (account, named, expected) in [
        ("Both", None, Some(Provider::Claude)),
        ("Both", Some(Provider::Codex), Some(Provider::Codex)),
        ("Lone", None, Some(Provider::Codex)),
        ("Plain", None, Some(Provider::Claude)),
        ("Plain", Some(Provider::Codex), None),
        ("Lone", Some(Provider::Claude), None),
    ] {
        let (_, folder) = folders.iter().find(|(name, _)| *name == account).unwrap();
        let new = NewChatHost {
            instance: account.into(),
            cwd: folder.path().to_str().unwrap().into(),
            record: ChatRecord(json!({"v": 1})),
            provider: named,
        };
        let host = window.call::<method::ChatHostCreate>(new).await;
        if let Some(provider) = expected {
            let host = host.unwrap();
            assert_eq!(host.provider, provider, "{account} {named:?}");
            made.push((host.id, provider));
        } else {
            let code = host.unwrap_err().code;
            assert_eq!(code, ErrorCode::ProviderMissing, "{account} {named:?}");
        }
    }
    let all = ChatHostQuery::default();
    let hosts = window.call::<method::ChatHostList>(all).await.unwrap();
    let mut listed: Vec<_> = hosts.into_iter().map(|it| (it.id, it.provider)).collect();
    listed.sort_by(|one, other| one.0.cmp(&other.0));
    made.sort_by(|one, other| one.0.cmp(&other.0));
    assert_eq!(listed, made, "the refused left none");
    daemon.stop().await;
}

#[tokio::test]
async fn only_the_apps_windows_may_ask() {
    let daemon = TestDaemon::start().await;
    let command_line = daemon.client().await;
    with_both(&command_line).await;
    let mut refusals = codex_refusals(&command_line).await;
    let records_too = RemoveProvider {
        deletes_records: true,
        ..removing(Provider::Codex)
    };
    refusals.push(refused::<method::InstanceRemoveProvider>(&command_line, records_too).await);
    for (method, error) in refusals {
        assert_eq!(error.code, ErrorCode::InvalidRequest, "{method}");
        assert_eq!(
            error.message, "only the app's windows may do this",
            "{method}"
        );
    }
    daemon.stop().await;
}

#[tokio::test]
async fn the_command_line_too_takes_either_out_and_adds_it_again() {
    let daemon = TestDaemon::start().await;
    let command_line = daemon.client().await;
    codex::create(&command_line, "Work", true).await;
    for provider in Provider::ALL {
        let taken = command_line.call::<method::InstanceRemoveProvider>(removing(provider));
        let left = taken.await.unwrap().instance;
        let has = Provider::ALL.map(|each| left.has(each));
        assert_eq!(has, Provider::ALL.map(|each| each != provider));
        let added = command_line.call::<method::InstanceAddProvider>(adding(provider));
        let now = added.await.unwrap().instance;
        assert!(now.has_claude && now.has_codex, "{provider}");
    }
    daemon.stop().await;
}

#[tokio::test]
async fn an_account_without_codex_says_so() {
    let daemon = TestDaemon::start().await;
    let window = window(&daemon).await;
    with_claude(&window).await;
    let mut refusals = codex_refusals(&window).await;
    let codex = removing(Provider::Codex);
    refusals.push(refused::<method::InstanceRemoveProvider>(&window, codex).await);
    for (method, error) in refusals {
        assert_eq!(error.code, ErrorCode::ProviderMissing, "{method}");
        assert_eq!(error.param("provider"), Some("Codex"), "{method}");
    }
    daemon.stop().await;
}

#[tokio::test]
async fn adding_what_it_has_changes_nothing_and_its_only_one_stays() {
    let daemon = TestDaemon::start().await;
    let window = window(&daemon).await;
    let made = with_claude(&window).await;
    let claude = Provider::Claude;
    let same = window.call::<method::InstanceAddProvider>(adding(claude));
    assert_eq!(same.await.unwrap().instance, made.instance);
    let (_, error) = refused::<method::InstanceRemoveProvider>(&window, removing(claude)).await;
    assert_eq!(error.code, ErrorCode::InvalidRequest);
    assert_eq!(error.param("reason"), Some("only_provider"));
    let now = window.call::<method::InstanceGet>(work()).await.unwrap();
    assert_eq!(now.instance, made.instance);
    daemon.stop().await;
}

#[tokio::test]
async fn while_linux_is_stopped_only_what_was_last_read_of_codex_is_there() {
    let daemon = TestDaemon::start().await;
    let window = window(&daemon).await;
    let account = with_both(&window).await.instance;
    assert!(account.has_claude && account.has_codex);
    let models = window.call::<method::CodexModelsGet>(work()).await.unwrap();
    let nothing_yet = CodexModels {
        instance: account.id,
        models: Vec::new(),
        default_model: None,
        read_at: None,
    };
    assert_eq!(models, nothing_yet);
    for (method, error) in [
        refused::<method::CodexRefresh>(&window, work()).await,
        refused::<method::CodexSignOut>(&window, work()).await,
        refused::<method::CodexInstructionsGet>(&window, work()).await,
        refused::<method::CodexInstructionsSet>(&window, rules("Work".into())).await,
    ] {
        assert_eq!(error.code, ErrorCode::InstanceNotRunning, "{method}");
        assert_eq!(error.param("account"), Some("claude1"), "{method}");
    }
    // Nobody signs in either: there is no page, and nothing to give up.
    let (_, error) = refused::<method::CodexOpenSignInPage>(&window, work()).await;
    assert_eq!(error.code, ErrorCode::NotFound);
    let nothing = window.call::<method::CodexCancelSignIn>(work()).await;
    nothing.unwrap();
    daemon.stop().await;
}

#[tokio::test]
async fn a_running_accounts_instructions_for_codex_are_asked_of_its_linux() {
    let daemon = TestDaemon::start().await;
    let window = window(&daemon).await;
    let id = codex::create(&window, "Running", true).await;
    codex::start(&window, id).await;
    // The simulated Linux has no files; a real one answers with `~/.codex/AGENTS.md`.
    for (method, error) in [
        refused::<method::CodexInstructionsGet>(&window, codex::target(id)).await,
        refused::<method::CodexInstructionsSet>(&window, rules(id.to_string())).await,
    ] {
        assert_eq!(error.code, ErrorCode::GuestUnreachable, "{method}");
    }
    daemon.stop().await;
}
