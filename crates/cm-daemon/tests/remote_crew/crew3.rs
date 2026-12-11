//! A phone that asked for 協作 as the third phone version shows it (`crew3`): 駕駛員's question
//! says how urgent it is and by when, a member's command comes with its own words and may be
//! approved for the rest of its task, and the handover page, flow, dashboard and decisions are
//! read. A phone with `crew2` alone is refused all of it, and reads what it did before.

use cm_proto::{RemoteAction, RemoteActivityQuery, RemoteOutcome, method};
use cm_remote::api::ApiError;
use serde_json::{Value, json};

use crate::setup::Crewed;
use crate::support::answer;

/// What the member asks to run.
const COMMAND: &str = "rm -rf build && make";

fn items<'a>(inbox: &'a Value, kind: &str) -> Vec<&'a Value> {
    inbox["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|item| item["kind"] == kind)
        .collect()
}

async fn with_features(crewed: &mut Crewed, features: Value) -> Value {
    crewed
        .call(
            "computer.get",
            json!({"chat": {"protocol": 1}, "features": features}),
        )
        .await
}

async fn activity(crewed: &Crewed, action: RemoteAction) -> Vec<RemoteOutcome> {
    let activity = crewed
        .app
        .call::<method::RemoteActivityList>(RemoteActivityQuery {
            phone: crewed.phone.id.clone(),
            limit: None,
        })
        .await
        .unwrap();
    activity
        .iter()
        .filter(|entry| entry.action == action)
        .map(|entry| entry.outcome)
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_phone_with_crew3_reads_what_pr9_added_and_approves_for_the_rest_of_a_task() {
    let mut crewed = Crewed::with_full_access().await;
    let described = with_features(&mut crewed, json!(["crew2", "crew3"])).await;
    assert_eq!(
        described["features"],
        json!(["crew2", "crew3"]),
        "{described}"
    );
    let methods = described["methods"].as_array().unwrap();
    for method in [
        "crew.handover",
        "crew.flow",
        "crew.dashboard",
        "crew.decisions",
    ] {
        assert!(methods.contains(&json!(method)), "{method}");
    }
    let project = crewed.whole.project().await;
    crewed.whole.add_members(&project.id).await;
    let mut lead = crewed.whole.goal(&project.id, "Fix the login page").await;
    let goal = lead.goal.id.clone();

    // 駕駛員 asks, urgently and by a time: the inbox and the goal say so.
    let asked = json!({
        "question": "Which database?", "options": ["SQLite", "Postgres"],
        "urgency": "high", "due_minutes": 30,
    });
    lead.call("ask_user", asked).await;
    let inbox = crewed
        .until("crew.inbox", json!({"project": project.id}), |inbox| {
            !items(inbox, "ask").is_empty()
        })
        .await;
    let ask = items(&inbox, "ask")[0].clone();
    assert_eq!(ask["urgency"], "high", "{inbox}");
    assert!(ask["due"].is_string(), "{inbox}");
    let shown = crewed.call("crew.goal", json!({"goal": goal})).await;
    assert_eq!(shown["asks"][0]["urgency"], "high", "{shown}");
    assert!(shown["counts"]["landed"].is_number(), "{shown}");
    let answered = json!({"goal": goal, "ask": ask["id"], "answer": "SQLite"});
    crewed.call("crew.answerAsk", answered).await;
    lead.hears("SQLite").await;

    // A member asks the person to run a command, in its own words: approved for good.
    let page = lead
        .start(json!([{"title": "The page", "spec": "Write the page.", "member": "前端"}]))
        .await
        .remove(0);
    let codex = crewed.whole.codex.run(&page, 1).await;
    let mut tools = crewed.whole.agent_tools(&codex.server()).await;
    let ask = json!({
        "question": "May I clean the build?", "command": COMMAND, "to": "you",
        "summary": "Deletes the build folder, then builds again.",
    });
    answer(tools.call("ask", ask.clone()).await.unwrap()).unwrap();
    codex.tell("say", "Asked.");
    let detail = crewed
        .until("crew.taskDetail", json!({"task": page}), |detail| {
            detail["task"]["question"]["command"].is_object()
        })
        .await;
    let question = &detail["task"]["question"];
    assert_eq!(
        question["summary"], "Deletes the build folder, then builds again.",
        "{detail}"
    );
    let inbox = crewed
        .call("crew.inbox", json!({"project": project.id}))
        .await;
    let card = items(&inbox, "approval")[0].clone();
    assert_eq!(card["command"]["text"], COMMAND, "{inbox}");
    assert!(card["summary"].is_string(), "{inbox}");
    // Approving for good is approving: with a no it is refused before anything is done.
    let refused = json!({"task": page, "question": question["id"], "approve": false,
                         "always": true});
    assert!(matches!(
        crewed.refused("crew.approve", refused).await,
        ApiError::Invalid { .. }
    ));
    let approve = json!({"task": page, "question": question["id"], "approve": true,
                         "always": true});
    crewed.call("crew.approve", approve).await;
    // Asked again, letter for letter: approved at once, without the person.
    let again = tools.call("ask", ask).await.unwrap();
    let again = answer(again).unwrap().to_string();
    assert!(
        again.contains("approved for the rest of this task"),
        "{again}"
    );
    assert_eq!(
        activity(&crewed, RemoteAction::CrewApproveAlways).await,
        [RemoteOutcome::Succeeded]
    );

    // What PR #9 added for the goal and the project is read; the dashboard is checked sooner.
    let handover = crewed.call("crew.handover", json!({"goal": goal})).await;
    assert_eq!(handover["goal"], goal.as_str(), "{handover}");
    assert!(
        handover["tasks"]
            .as_array()
            .is_some_and(|tasks| !tasks.is_empty())
    );
    let flow = crewed.call("crew.flow", json!({"goal": goal})).await;
    assert_eq!(flow["goal"], goal.as_str(), "{flow}");
    let dashboard = crewed
        .call("crew.dashboard", json!({"project": project.id}))
        .await;
    assert_eq!(dashboard["hasCommand"], false, "{dashboard}");
    let refreshed = json!({"project": project.id, "refresh": true});
    crewed.call("crew.dashboard", refreshed).await;
    assert_eq!(
        activity(&crewed, RemoteAction::CrewDashboard).await,
        [RemoteOutcome::Succeeded]
    );
    let decisions = crewed
        .call("crew.decisions", json!({"project": project.id}))
        .await;
    let first = &decisions["decisions"][0];
    assert_eq!(first["answer"], "SQLite", "{decisions}");
    assert_eq!(first["urgency"], "high", "{decisions}");

    // The switches of a project's leads are the person's to change, within their bounds.
    let update =
        json!({"project": project.id, "leadsOpenGoals": false, "maxOpenGoals": 3, "maxWatches": 8});
    let changed = crewed.call("crew.updateProject", update).await;
    assert_eq!(changed["leadsOpenGoals"], false, "{changed}");
    assert_eq!(changed["maxOpenGoals"], 3, "{changed}");
    assert_eq!(changed["maxWatches"], 8, "{changed}");
    for wrong in [
        json!({"project": project.id, "maxOpenGoals": 0}),
        json!({"project": project.id, "maxWatches": 129}),
    ] {
        assert!(matches!(
            crewed.refused("crew.updateProject", wrong).await,
            ApiError::Invalid { .. }
        ));
    }
    crewed.assert_kept_to_itself(&[]);

    // A phone with `crew2` alone reads none of it, and is refused what is `crew3`'s.
    crewed.phone.connect().await;
    with_features(&mut crewed, json!(["crew2"])).await;
    let unsupported = |error: ApiError| matches!(error, ApiError::Unsupported { .. });
    assert!(unsupported(
        crewed.refused("crew.handover", json!({"goal": goal})).await
    ));
    for crew3 in [
        json!({"project": project.id, "leadsOpenGoals": true}),
        json!({"project": project.id, "maxWatches": 16}),
    ] {
        assert!(unsupported(
            crewed.refused("crew.updateProject", crew3).await
        ));
    }
    let always = json!({"task": page, "question": "q1", "approve": true, "always": true});
    assert!(unsupported(crewed.refused("crew.approve", always).await));
    let older = crewed.call("crew.goal", json!({"goal": goal})).await;
    assert!(older["counts"].get("landed").is_none(), "{older}");
    let older = crewed.call("crew.overview", json!({})).await;
    let shown = older["projects"]
        .as_array()
        .unwrap()
        .iter()
        .find(|shown| shown["id"] == project.id.as_str())
        .unwrap_or_else(|| panic!("{older}"));
    assert!(shown.get("leadsOpenGoals").is_none(), "{older}");
    assert!(shown.get("maxWatches").is_none(), "{older}");
}
