//! An account's Codex in 協作 over a real session (remote.md, Codex): to a phone given `codex` it
//! is a worker of its own, which may lead a new project; to any other it is a name on what it
//! does, and on no list.
#![cfg(unix)]

use cm_proto::{Event, TeamMemberRef};
use cm_remote::api::ApiError;
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

use super::api::Api;
use super::crew2::{heard, phone};
use crate::crew::tests::fixture;
use crate::remote::crew::view;
use crate::remote::testing::crew as sample;

/// Every worker the phone lists, and its name.
async fn listed(api: &mut Api) -> Vec<(Value, Value)> {
    let overview = api.call("crew.overview", json!({})).await.unwrap();
    let workers = overview["workers"].as_array().unwrap().iter();
    workers
        .map(|worker| (worker["worker"].clone(), worker["name"].clone()))
        .collect()
}

#[tokio::test(start_paused = true)]
async fn an_accounts_codex_is_listed_and_leads_where_the_phone_knows_codex() {
    let mut fixture = fixture().await;
    fixture.account_has(true, true).await;
    let boss = view::account(fixture.account());
    let (claude, codex) = (json!({ "account": boss }), json!({ "codex": boss }));
    let folder = view::folder::id_of(&fixture.root.join("repo").display().to_string());
    let create = |key: &str, provider: Option<&str>| {
        let mut create = json!({ "key": key, "name": key, "folders": [folder], "lead": boss });
        if let Some(provider) = provider {
            create["leadProvider"] = json!(provider);
        }
        create
    };
    let led_by = |project: Result<Value, ApiError>| {
        let lead = project.map(|project| project["members"][0].clone());
        lead.map(|lead| (lead["worker"].clone(), lead["workerName"].clone()))
    };
    let named = |worker: &Value, name: &str| (worker.clone(), json!(name));

    let (_told, mut newer) = phone(&fixture, &["crew2", "codex"]).await;
    let workers = listed(&mut newer).await;
    for (worker, name) in [(&claude, "Boss · Claude"), (&codex, "Boss · Codex")] {
        assert!(workers.contains(&named(worker, name)), "{workers:?}");
    }
    for (provider, worker, name) in [
        (None, &claude, "Boss · Claude"),
        (Some("claude"), &claude, "Boss · Claude"),
        (Some("codex"), &codex, "Boss · Codex"),
    ] {
        let key = format!("new-{}", provider.unwrap_or("absent"));
        let made = newer
            .call("crew.createProject", create(&key, provider))
            .await;
        assert_eq!(led_by(made), Ok(named(worker, name)));
    }

    let (_told, mut older) = phone(&fixture, &["crew2"]).await;
    let seen = listed(&mut older).await;
    let mut known = workers.clone();
    known.retain(|(worker, _)| *worker != codex);
    assert_eq!(seen, known, "all but the account's Codex");
    let made = older.call("crew.createProject", create("old", None)).await;
    assert_eq!(led_by(made), Ok(named(&claude, "Boss · Claude")));
    let refused = older.call("crew.createProject", create("old2", Some("codex")));
    assert_eq!(
        refused.await,
        Err(ApiError::Unsupported {
            what: "codex".into()
        })
    );
    let overview = older.call("crew.overview", json!({})).await.unwrap();
    let projects = overview["projects"].as_array().unwrap();
    let codexs = projects
        .iter()
        .find(|project| project["name"] == "new-codex");
    let lead = &codexs.unwrap()["members"][0];
    assert_eq!(lead["worker"], "unknown", "{lead}");
    assert_eq!(lead["workerName"], "Boss · Codex");
}

#[tokio::test(start_paused = true)]
async fn what_becomes_of_it_only_a_phone_with_codex_hears() {
    let fixture = fixture().await;
    let claude = sample::worker("ready");
    let mut codex = claude.clone();
    codex.worker = TeamMemberRef::Codex(claude.worker.account().unwrap());
    let codexs: &[&str] = &["crew2", "codex"];
    for (features, said) in [
        (codexs, &["account", "account_codex"][..]),
        (&codexs[..1], &["account"][..]),
    ] {
        let (told, mut api) = phone(&fixture, features).await;
        api.call("crew.watch", json!({})).await.unwrap();
        let workers = vec![claude.clone(), codex.clone()];
        told.events.send(Event::CrewWorkers(workers)).ok();
        let mut kinds: Vec<Value> = heard(&mut api)
            .await
            .into_iter()
            .flat_map(|body| match body["changes"].as_array() {
                Some(changes) => changes.clone(),
                None => vec![body],
            })
            .filter(|change| change["kind"] == "worker")
            .map(|change| change["worker"]["kind"].clone())
            .collect();
        kinds.sort_by_key(Value::to_string);
        assert_eq!(json!(kinds), json!(said), "{features:?}");
    }
}
