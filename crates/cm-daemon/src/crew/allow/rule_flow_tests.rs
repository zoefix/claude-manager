//! A goal's rules end to end (SRPTGR5E): one approves only once the person confirmed it, leaving
//! a record each time, and the person decides several commands at once.

// The fixture runs git and Mac paths.
#![cfg(unix)]
#![allow(clippy::unwrap_used)]

use cm_proto::{
    ApproveCrewCommands, CrewApprovalTarget, CrewEventKind, CrewInboxKind, CrewRuleDecision,
    CrewRuleHitsQuery, CrewRuleState, CrewTaskState, DecideCrewRule,
};
use pretty_assertions::assert_eq;
use serde_json::json;

use super::tests::{ask, asked};
use crate::crew::tests::fixture;

#[tokio::test(start_paused = true)]
async fn a_rule_approves_only_once_the_person_confirmed_it_and_leaves_a_record() {
    let fixture = fixture().await;
    let refused = fixture
        .lead("answer", json!({"rule": "prefix:bash -c"}))
        .await
        .unwrap_err();
    assert!(refused.contains("shell"), "{refused}");
    let proposed = fixture
        .lead(
            "answer",
            json!({"rule": "prefix:cargo test", "answer": "Tests only read."}),
        )
        .await
        .unwrap();
    let rule = proposed["proposed"]["id"].as_str().unwrap().to_owned();
    assert!(
        fixture
            .lead("answer", json!({"rule": "prefix:cargo test"}))
            .await
            .is_err(),
        "the goal has it already"
    );
    let inbox = fixture.crew.inbox(&fixture.project).await.unwrap();
    let item = inbox
        .items
        .iter()
        .find(|item| item.kind == CrewInboxKind::Rule)
        .unwrap();
    assert_eq!(item.id.as_deref(), Some(rule.as_str()));
    assert_eq!(item.text.as_deref(), Some("Tests only read."));
    assert_eq!(item.detail.as_deref(), Some("prefix:cargo test"));

    // Proposed is not active: the command is asked.
    let (task, mut run) = fixture.playing("Front").await;
    let question = asked(&fixture, &task, "cargo test -p app").await;
    run.turn_ended("Asked.").await;
    let denied = json!({"task": task, "approve": false, "question": question});
    fixture.lead("answer", denied).await.unwrap();
    run.message().await;
    fixture.until(&task, CrewTaskState::Working).await;

    let deciding = |decision| DecideCrewRule {
        goal: fixture.goal.clone(),
        rule: rule.clone(),
        decision,
    };
    assert!(
        fixture
            .crew
            .decide_rule(deciding(CrewRuleDecision::Revoke))
            .await
            .is_err()
    );
    let goal = fixture
        .crew
        .decide_rule(deciding(CrewRuleDecision::Confirm))
        .await
        .unwrap();
    assert_eq!(goal.rules[0].state, CrewRuleState::Active);
    assert!(fixture.read_news().await.contains("confirmed your rule"));

    let said = fixture
        .member(&task, "ask", ask("cargo test -p app"))
        .await
        .unwrap();
    assert_eq!(said["asked"], false, "{said}");
    let approval = said["approved"].as_str().unwrap();
    assert!(
        approval.starts_with("[Claude Manager approval] A rule the person confirmed"),
        "{approval}"
    );
    for asked_anyway in ["cargo test -p app; rm -rf /", "cargo testing"] {
        let said = fixture
            .member(&task, "ask", ask(asked_anyway))
            .await
            .unwrap();
        assert_eq!(said["asked"], true, "{asked_anyway}: {said}");
        run.turn_ended("Asked.").await;
        let open = fixture.view(&task).await.question.unwrap().id;
        let denied = json!({"task": task, "approve": false, "question": open});
        fixture.lead("answer", denied).await.unwrap();
        run.message().await;
        fixture.until(&task, CrewTaskState::Working).await;
    }

    let hits = fixture
        .crew
        .rule_hits(CrewRuleHitsQuery {
            goal: fixture.goal.clone(),
            rule: None,
            limit: None,
        })
        .await
        .unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(
        (hits[0].rule.as_str(), hits[0].command.as_str()),
        (rule.as_str(), "cargo test -p app")
    );
    let goal = fixture.crew.goal_view(&fixture.goal).unwrap();
    assert_eq!(goal.rules[0].hits, 1);
    let history = fixture.crew.task_detail(&task).await.unwrap().history;
    assert!(history.iter().any(|event| {
        event.what == CrewEventKind::Approved
            && event
                .text
                .as_deref()
                .is_some_and(|text| text.contains("approved by rule"))
    }));
    let listed = fixture.lead("answer", json!({"rule": ""})).await.unwrap();
    assert_eq!(listed["rules"][0]["id"], rule.as_str(), "{listed}");
    assert_eq!(
        listed["hits"][0]["command"], "cargo test -p app",
        "{listed}"
    );

    // Revoked, it approves nothing.
    let goal = fixture
        .crew
        .decide_rule(deciding(CrewRuleDecision::Revoke))
        .await
        .unwrap();
    assert!(goal.rules.is_empty());
    assert!(fixture.read_news().await.contains("revoked your rule"));
    let said = fixture
        .member(&task, "ask", ask("cargo test -p app"))
        .await
        .unwrap();
    assert_eq!(said["asked"], true, "{said}");
}

#[tokio::test(start_paused = true)]
async fn a_rule_proposed_outlives_a_restart() {
    let mut fixture = fixture().await;
    let proposed = fixture
        .lead("answer", json!({"rule": "exact:make lint"}))
        .await
        .unwrap();
    let rule = proposed["proposed"]["id"].as_str().unwrap().to_owned();
    fixture.restart().await;
    let goal = fixture.crew.goal_view(&fixture.goal).unwrap();
    assert_eq!(goal.rules.len(), 1);
    assert_eq!(
        (goal.rules[0].id.as_str(), goal.rules[0].state),
        (rule.as_str(), CrewRuleState::Proposed)
    );
}

#[tokio::test(start_paused = true)]
async fn the_person_decides_several_commands_at_once_each_on_its_own() {
    let fixture = fixture().await;
    let (one, mut first) = fixture.playing("Codex").await;
    let (two, mut second) = fixture.playing("Codex").await;
    let mut to_person = ask("git push origin HEAD");
    to_person["to"] = json!("you");
    fixture
        .member(&one, "ask", to_person.clone())
        .await
        .unwrap();
    let asked_one = fixture.until(&one, CrewTaskState::Asking).await;
    to_person["command"] = json!("rm -rf build");
    fixture.member(&two, "ask", to_person).await.unwrap();
    let asked_two = fixture.until(&two, CrewTaskState::Asking).await;
    first.turn_ended("Asked.").await;
    second.turn_ended("Asked.").await;
    let target = |task: &str, question: &str| CrewApprovalTarget {
        task: task.to_owned(),
        question: question.to_owned(),
    };
    let outcomes = fixture
        .crew
        .approve_many(ApproveCrewCommands {
            items: vec![
                target(&one, &asked_one.question.unwrap().id),
                target(&two, "qgone"),
                target(&two, &asked_two.question.unwrap().id),
            ],
            approve: true,
            note: None,
            always: false,
        })
        .await
        .unwrap();
    let results: Vec<(String, Option<String>)> = outcomes
        .iter()
        .map(|outcome| (outcome.id.clone(), outcome.reason.clone()))
        .collect();
    assert_eq!(
        results,
        [
            (one.clone(), None),
            (two.clone(), Some("answered".into())),
            (two.clone(), None),
        ]
    );
    first.message().await;
    second.message().await;
    fixture.until(&one, CrewTaskState::Working).await;
    fixture.until(&two, CrewTaskState::Working).await;
    let none = fixture
        .crew
        .approve_many(ApproveCrewCommands {
            items: Vec::new(),
            approve: true,
            note: None,
            always: false,
        })
        .await
        .unwrap_err();
    assert_eq!(none.param("reason"), Some("count"));
}
