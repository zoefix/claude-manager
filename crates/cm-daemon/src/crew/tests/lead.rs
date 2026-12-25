//! A lead's tools: batches, checks, receipts, merging, landing, what comes back as news.

use cm_proto::{CrewLandingProblem, CrewTaskState, TeamMemberRef, UpdateCrewProject};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

use super::fixture;
use crate::crew::engine::{End, Input, Start};
use crate::crew::git::{Keeping, Landed, Merged};

#[tokio::test(start_paused = true)]
async fn one_bad_item_of_a_batch_does_not_stop_the_others() {
    let fixture = fixture().await;
    let answer = fixture
        .lead(
            "start",
            json!({"tasks": [
                {"title": "One", "spec": "x", "member": "front"},
                {"title": "Two", "spec": "x", "member": "Nobody"},
                {"title": "Three", "spec": "x", "member": "Codex", "depends_on": ["#1"], "ref": "ISSUE-7"},
                {"title": "Four", "spec": "x", "member": "Codex", "depends_on": ["#2"]},
                {"title": "Five", "spec": "x", "member": "Codex", "depends_on": ["-x"]},
                {"title": "Six", "spec": "x", "member": "Pilot"},
                {"title": "Seven", "spec": "x", "member": "Codex", "uses": ["GPU"]},
                {"title": "Eight", "spec": "x"},
                {"title": "Nine", "spec": "password = hunter2hunter2hunter2", "member": "Codex"},
            ]}),
        )
        .await
        .unwrap();
    let tasks = answer["tasks"].as_array().unwrap();
    let error = |at: usize| tasks[at]["error"].as_str().unwrap_or_default().to_owned();
    assert_eq!(tasks[0]["state"], "working");
    assert_eq!(tasks[0]["member"], "Front");
    assert!(
        error(1).contains("its members are: Front, Codex"),
        "{}",
        error(1)
    );
    assert_eq!(tasks[2]["wait"]["reason"], "dependency");
    assert_eq!(tasks[2]["wait"]["tasks"][0], tasks[0]["id"]);
    assert_eq!(tasks[2]["ref"], "ISSUE-7");
    assert!(error(3).contains("was not made"), "{}", error(3));
    assert!(error(4).contains("not a task id"), "{}", error(4));
    assert!(error(5).contains("is a pilot"), "{}", error(5));
    assert!(error(6).contains("no capacity GPU"), "{}", error(6));
    assert!(error(7).contains("name the member"), "{}", error(7));
    assert!(error(8).contains("looks like a key"), "{}", error(8));
    assert!(answer["next"].as_str().unwrap().contains("Fix the items"));

    let too_many: Vec<Value> = (0..21)
        .map(|_| json!({"title": "x", "spec": "x", "member": "Front"}))
        .collect();
    let refused = fixture
        .lead("start", json!({"tasks": too_many}))
        .await
        .unwrap_err();
    assert!(refused.contains("1 to 20"));
    let long =
        json!({"tasks": [{"title": "x", "spec": "y".repeat(32 * 1024 + 1), "member": "Front"}]});
    let answer = fixture.lead("start", long).await.unwrap();
    assert!(
        answer["tasks"][0]["error"]
            .as_str()
            .unwrap()
            .contains("32 KiB")
    );
}

/// CM6XAMCH, AMB53H98-5, 5KZ6WH8B-4.
#[tokio::test(start_paused = true)]
async fn start_says_which_tasks_wait_for_a_member_that_rests_and_until_when() {
    let fixture = fixture().await;
    let until = jiff::Timestamp::now() + jiff::SignedDuration::from_hours(13);
    fixture
        .crew
        .worker_limited(
            &TeamMemberRef::Agent("a0001".into()).into(),
            Some(until),
            "",
        )
        .await;
    let items = json!({"tasks": [
        {"title": "One", "spec": "x", "member": "Front"},
        {"title": "Two", "spec": "x", "member": "Codex"},
        {"title": "Three", "spec": "x", "member": "Codex"},
    ]});
    let answer = fixture.lead("start", items).await.unwrap();
    let tasks = answer["tasks"].as_array().unwrap();
    assert!(tasks[0]["wait"].is_null());
    assert_eq!(tasks[1]["wait"]["reason"], "resting");
    assert!(tasks.iter().all(|task| task["since"].is_string()));
    let next = answer["next"].as_str().unwrap();
    let said = format!(
        "{}, {} wait for Codex, which rests until {}.",
        tasks[1]["id"].as_str().unwrap(),
        tasks[2]["id"].as_str().unwrap(),
        until
            .to_zoned(jiff::tz::TimeZone::system())
            .strftime("%Y-%m-%d %H:%M %:z"),
    );
    assert!(next.starts_with(&said), "{next}");
    assert!(next.contains("move what cannot wait"), "{next}");

    // Nobody knows when one that is signed out is back.
    fixture
        .crew
        .worker_unavailable(
            &TeamMemberRef::Account(fixture.other).into(),
            cm_proto::CrewProblem::SignedOut,
            "",
        )
        .await;
    let items = json!({"tasks": [
        {"title": "Four", "spec": "x", "member": "Front"},
        {"title": "Five", "spec": "x", "member": "Nobody"},
    ]});
    let answer = fixture.lead("start", items).await.unwrap();
    let next = answer["next"].as_str().unwrap();
    assert!(next.starts_with("Fix the items"), "{next}");
    assert!(next.contains("which cannot work now"), "{next}");
}

#[tokio::test(start_paused = true)]
async fn sixty_tasks_a_minute_for_one_goal() {
    let fixture = fixture().await;
    let batch = |count: usize| {
        let items: Vec<Value> = (0..count)
            .map(|_| json!({"title": "x", "spec": "x", "member": "Codex"}))
            .collect();
        json!({"tasks": items})
    };
    for _ in 0..3 {
        fixture.lead("start", batch(20)).await.unwrap();
    }
    let answer = fixture.lead("start", batch(1)).await.unwrap();
    assert!(
        answer["tasks"][0]["error"]
            .as_str()
            .unwrap()
            .contains("at most 60 tasks a minute")
    );
    tokio::time::sleep(std::time::Duration::from_secs(61)).await;
    let answer = fixture.lead("start", batch(1)).await.unwrap();
    assert!(answer["tasks"][0]["id"].is_string());
}

#[tokio::test(start_paused = true)]
async fn members_says_who_is_free_and_who_could_be_added() {
    let fixture = fixture().await;
    fixture.start("Codex").await;
    fixture
        .crew
        .update_project(UpdateCrewProject {
            project: fixture.project.clone(),
            capacities: Some(vec![cm_proto::CrewCapacity {
                name: "建置".into(),
                limit: 2,
            }]),
            ..UpdateCrewProject::default()
        })
        .await
        .unwrap();
    let answer = fixture.lead("members", json!({})).await.unwrap();
    let members = answer["members"].as_array().unwrap();
    assert_eq!(members.len(), 3);
    let codex = members
        .iter()
        .find(|member| member["name"] == "Codex")
        .unwrap();
    assert_eq!(
        (&codex["seats"], &codex["free_seats"]),
        (&json!(2), &json!(1))
    );
    assert_eq!(codex["state"], "working");
    assert_eq!(answer["capacities"][0]["name"], "建置");
    let text = answer.to_string();
    assert!(!text.contains('@'), "no emails: {text}");
    assert!(
        !text.contains(fixture.root.to_str().unwrap()),
        "no paths: {text}"
    );
}

#[tokio::test(start_paused = true)]
async fn a_task_of_another_goal_is_not_this_leads() {
    let fixture = fixture().await;
    let task = fixture.start("Front").await;
    let other = fixture
        .crew
        .start_goal(cm_proto::StartCrewGoal {
            project: fixture.project.clone(),
            text: "Another".into(),
            images: Vec::new(),
            folder: None,
            lead: None,
            base: None,
        })
        .await
        .unwrap();
    for (tool, arguments) in [
        ("read", json!({"task": task})),
        ("send", json!({"task": task, "text": "x"})),
        ("stop", json!({"task": task})),
        ("close", json!({"task": task, "how": "kept"})),
        ("move", json!({"task": task, "member": "Codex"})),
    ] {
        let error = fixture
            .crew
            .call_lead_tool(&other.id, tool, arguments)
            .await
            .unwrap_err();
        assert!(error.contains("another goal"), "{tool}: {error}");
    }
    let merged = fixture
        .crew
        .call_lead_tool(
            &other.id,
            "merge",
            json!({"tasks": [task, "tzzzzz", "--x"]}),
        )
        .await
        .unwrap();
    assert!(
        merged["results"]
            .as_array()
            .unwrap()
            .iter()
            .all(|one| one["reason"].is_string())
    );
}

#[tokio::test(start_paused = true)]
async fn another_member_goes_on_from_the_branch() {
    let fixture = fixture().await;
    let (task, mut run) = fixture.playing("Front").await;
    fixture
        .member(&task, "note", json!({"text": "half of it"}))
        .await
        .unwrap();
    let moved = fixture
        .lead("move", json!({"task": task, "member": "codex"}))
        .await
        .unwrap();
    assert_eq!(moved["task"]["member"], "Codex");
    assert_eq!(
        moved["task"]["state"], "waiting",
        "until the first run ended"
    );
    assert!(matches!(run.heard().await, Input::Stop));
    run.end(End::Stopped);
    let run = fixture.engines.next().await;
    assert_eq!(run.spec.worker, TeamMemberRef::Agent("a0001".into()));
    assert_eq!(
        run.spec.worktree,
        fixture.root.join(&task),
        "the same place"
    );
    match &run.spec.start {
        Start::Fresh { prompt } => assert!(prompt.contains("half of it"), "{prompt}"),
        other @ Start::Resume { .. } => panic!("a new member's own conversation: {other:?}"),
    }
    assert_eq!(fixture.news(), "", "what the lead did is no news");
    let to_lead = fixture
        .lead("move", json!({"task": task, "member": "Pilot"}))
        .await
        .unwrap_err();
    assert!(to_lead.contains("is a pilot"), "{to_lead}");
}

#[tokio::test(start_paused = true)]
async fn a_merge_closes_the_task_and_a_conflict_changes_nothing() {
    let fixture = fixture().await;
    let (task, run) = fixture.playing("Front").await;
    let working = fixture
        .lead("merge", json!({"tasks": [task]}))
        .await
        .unwrap();
    assert_eq!(working["results"][0]["result"], "refused");
    assert!(
        working["results"][0]["reason"]
            .as_str()
            .unwrap()
            .contains("still works")
    );
    fixture
        .member(
            &task,
            "report",
            json!({"outcome": "succeeded", "summary": "x"}),
        )
        .await
        .unwrap();
    run.turn_ended("bye").await;
    fixture.until(&task, CrewTaskState::Done).await;
    *fixture.places.merges.lock().unwrap() = vec![
        Ok(Merged::Done {
            commit: "c".repeat(40),
            cleaned: crate::crew::git::Cleaned::GONE,
        }),
        Err("git said no".into()),
        Ok(Merged::Conflict(vec!["a.rs".into()])),
    ];
    let dependent = fixture
        .start_with("Codex", json!({"depends_on": [task]}))
        .await;
    // The first try waits for its program to end.
    let crew = std::sync::Arc::clone(&fixture.crew);
    let (goal, id) = (fixture.goal.clone(), task.clone());
    let merging = tokio::spawn(async move {
        crew.call_lead_tool(&goal, "merge", json!({"tasks": [id]}))
            .await
    });
    let mut run = run;
    assert!(matches!(run.heard().await, Input::Stop));
    run.end(End::Stopped);
    let conflict = merging.await.unwrap().unwrap();
    assert_eq!(conflict["results"][0]["result"], "conflict");
    assert_eq!(conflict["results"][0]["files"][0], "a.rs");
    assert!(
        conflict["next"]
            .as_str()
            .unwrap()
            .contains("resolve the files")
    );
    assert_eq!(fixture.view(&task).await.state, CrewTaskState::Done);
    let refused = fixture
        .lead("merge", json!({"tasks": [task]}))
        .await
        .unwrap();
    assert_eq!(refused["results"][0]["reason"], "git said no");

    let merged = fixture
        .lead("merge", json!({"tasks": [task]}))
        .await
        .unwrap();
    assert_eq!(merged["results"][0]["result"], "merged");
    assert_eq!(merged["results"][0]["task"]["title"], "Do it");
    assert_eq!(merged["ahead"], 1);
    let landing = fixture
        .crew
        .goal_view(&fixture.goal)
        .unwrap()
        .landing
        .unwrap();
    assert_eq!(
        (landing.state, landing.ahead),
        (cm_proto::CrewLandingState::Open, 1),
        "kept current"
    );
    let view = fixture.view(&task).await;
    assert_eq!(view.state, CrewTaskState::Closed);
    assert_eq!(view.worktree, None);
    assert_eq!(view.closed.unwrap().commit, Some("c".repeat(40)));
    assert_eq!(
        fixture.engines.next().await.spec.task,
        dependent,
        "what depended on it starts"
    );
    assert_eq!(fixture.read_news().await.matches("reports done").count(), 1);
    let again = fixture
        .lead("merge", json!({"tasks": [task]}))
        .await
        .unwrap();
    assert!(
        again["results"][0]["reason"]
            .as_str()
            .unwrap()
            .contains("closed")
    );
}

#[tokio::test(start_paused = true)]
async fn closing_says_what_becomes_of_the_branch() {
    let fixture = fixture().await;
    let (task, run) = fixture.playing("Front").await;
    let merged = fixture
        .lead("close", json!({"task": task, "how": "merged"}))
        .await
        .unwrap_err();
    assert!(merged.contains("merge the task instead"));
    let discard = json!({"task": task, "how": "discarded"});
    let refused = fixture.lead("close", discard.clone()).await.unwrap_err();
    assert!(refused.contains("stop it first"), "{refused}");
    fixture.lead("stop", json!({"task": task})).await.unwrap();
    let mut run = run;
    assert!(matches!(run.heard().await, Input::Stop));
    run.end(End::Stopped);
    fixture.lead("close", discard).await.unwrap();
    assert_eq!(
        *fixture.places.cleaned.lock().unwrap(),
        [(task.clone(), Keeping::Nothing)]
    );
    // What depends on a discarded one is the lead's to handle.
    let dependent = fixture
        .start_with("Codex", json!({"depends_on": [task]}))
        .await;
    let view = fixture.view(&dependent).await;
    assert_eq!(view.next, cm_proto::CrewNext::Lead);
    assert_eq!(view.wait.unwrap().tasks, [task]);
}

#[tokio::test(start_paused = true)]
async fn landing_says_what_is_in_the_way() {
    let fixture = fixture().await;
    let nothing = fixture.lead("land", json!({})).await.unwrap_err();
    assert!(nothing.contains("no branch yet"));
    let (_task, _run) = fixture.playing("Front").await;
    *fixture.places.landed.lock().unwrap() = Some(Landed::Blocked {
        into: "main".into(),
        problem: CrewLandingProblem::Dirty,
        files: vec!["a.rs".into()],
    });
    let blocked = fixture.lead("land", json!({})).await.unwrap();
    assert_eq!(blocked["landing"]["problem"], "dirty");
    assert_eq!(blocked["landing"]["files"][0], "a.rs");
    *fixture.places.landed.lock().unwrap() = Some(Landed::Done {
        into: "main".into(),
        commit: "d".repeat(40),
    });
    let landed = fixture.lead("land", json!({})).await.unwrap();
    assert_eq!(
        (&landed["landing"]["state"], &landed["landing"]["into"]),
        (&json!("landed"), &json!("main"))
    );
    fixture
        .crew
        .update_project(UpdateCrewProject {
            project: fixture.project.clone(),
            ask_before_landing: Some(true),
            ..UpdateCrewProject::default()
        })
        .await
        .unwrap();
    let asks = fixture.lead("land", json!({})).await.unwrap();
    assert_eq!(asks["landing"]["problem"], "ask_first");
    let goal = fixture
        .crew
        .land_goal_by(&fixture.goal, crate::crew::actions::By::You, true)
        .await
        .unwrap();
    assert_eq!(
        goal.landing.unwrap().state,
        cm_proto::CrewLandingState::Landed,
        "the person lands it"
    );
}

#[tokio::test(start_paused = true)]
async fn the_handbook_is_the_projects() {
    let fixture = fixture().await;
    fixture
        .lead("notes", json!({"text": "Run just check."}))
        .await
        .unwrap();
    let read = fixture.lead("notes", json!({})).await.unwrap();
    assert_eq!(read["text"], "Run just check.");
    let refused = fixture
        .lead(
            "notes",
            json!({"text": concat!("token: ghp", "_0123456789abcdefghijABCDEFGHIJ012345")}),
        )
        .await
        .unwrap_err();
    assert!(refused.contains("looks like a key"));
}

#[tokio::test(start_paused = true)]
async fn reading_a_task_gives_what_a_lead_needs() {
    let fixture = fixture().await;
    let (task, run) = fixture.playing("Codex").await;
    run.say(crate::crew::engine::Output::Items(vec![
        cm_proto::TeamJobItem::Text {
            text: "looking around".into(),
            group: None,
            parent: None,
        },
    ]))
    .await;
    fixture.until_that(&task, |view| view.has_transcript).await;
    let read = fixture.lead("read", json!({"task": task})).await.unwrap();
    assert_eq!(read["spec"], "All of it.");
    let words = read["last_words"].as_str().unwrap();
    let (open, close) = (words.lines().next().unwrap(), words.lines().last().unwrap());
    assert!(
        open.starts_with("<data ") && close == open.replace("<", "</"),
        "{words}"
    );
    assert_eq!(words.lines().nth(1), Some("looking around"));
    assert!(read["next"].is_string());
    let page = fixture
        .crew
        .transcript(cm_proto::TeamTranscriptQuery {
            job: task.clone(),
            after: None,
            before: None,
            limit: None,
        })
        .await
        .unwrap();
    assert_eq!(page.events.len(), 1);
    assert_eq!(page.next, 2);

    let list = fixture
        .lead("tasks", json!({"state": ["working"], "member": "codex"}))
        .await
        .unwrap();
    assert_eq!(list["total"], 1);
    let none = fixture
        .lead("tasks", json!({"state": ["closed"]}))
        .await
        .unwrap();
    assert_eq!(none["total"], 0);
}

#[tokio::test(start_paused = true)]
async fn a_task_runs_at_its_own_speed_or_its_cards() {
    let fixture = fixture().await;
    let listed = |tiers: &[(&str, &str)]| {
        let tiers: Vec<Value> = tiers
            .iter()
            .map(|(id, name)| json!({"id": id, "name": name}))
            .collect();
        json!({"data": [{"id": "gpt-6", "isDefault": true, "serviceTiers": tiers}]})
    };
    // Until Codex listed them, what the card says goes as it is.
    let codex = {
        let project = fixture.crew.project(&fixture.project).unwrap();
        project.member_named("Codex").unwrap().clone()
    };
    fixture
        .crew
        .update_member(cm_proto::UpdateCrewMember {
            project: fixture.project.clone(),
            id: codex.id.clone(),
            member: cm_proto::NewCrewMember {
                tier: Some("priority".into()),
                ..super::card("Codex", codex.worker.clone(), 4)
            },
        })
        .await
        .unwrap();
    fixture.start("Codex").await;
    assert_eq!(
        fixture.engines.next().await.spec.tier.as_deref(),
        Some("priority")
    );

    fixture
        .team
        .list_codex_models(&listed(&[("priority", "Fast"), ("ultrafast", "Ultrafast")]));
    let members = fixture.lead("members", json!({})).await.unwrap();
    let shown = members["members"]
        .as_array()
        .unwrap()
        .iter()
        .find(|member| member["name"] == "Codex")
        .unwrap();
    assert_eq!(
        shown["tiers"][1],
        json!({"id": "ultrafast", "label": "Ultrafast"})
    );
    let task = fixture
        .start_with("Codex", json!({"tier": "ultrafast"}))
        .await;
    assert_eq!(
        fixture.engines.next().await.spec.tier.as_deref(),
        Some("ultrafast")
    );
    let detail = fixture.crew.task_detail(&task).await.unwrap();
    assert_eq!(detail.tier.as_deref(), Some("ultrafast"));
    let answer = fixture
        .lead(
            "start",
            json!({"tasks": [
                {"title": "x", "spec": "x", "member": "Codex", "tier": "warp"},
                {"title": "x", "spec": "x", "member": "Codex", "tier": "--yolo"},
                {"title": "x", "spec": "x", "member": "Front", "tier": "priority"},
                {"title": "x", "spec": "x", "member": "Codex", "tier": "default"},
            ]}),
        )
        .await
        .unwrap();
    let error = |at: usize| answer["tasks"][at]["error"].as_str().unwrap_or_default();
    assert!(error(0).contains("lists: priority, ultrafast"), "{answer}");
    assert!(error(1).contains("members shows them"), "{answer}");
    assert!(error(2).contains("no speeds"), "{answer}");
    assert_eq!(
        fixture.engines.next().await.spec.tier.as_deref(),
        Some("default"),
        "the standard one is always there"
    );

    // Another plan, or another model, without it: Codex's own setting.
    fixture.team.list_codex_models(&listed(&[]));
    fixture.start("Codex").await;
    assert_eq!(fixture.engines.next().await.spec.tier, None);
}

#[tokio::test(start_paused = true)]
async fn connections_are_let_in_by_their_runs_tokens() {
    let fixture = fixture().await;
    let (task, run) = fixture.playing("Front").await;
    let server = format!("builtin:task/{task}/{}", run.spec.tools.token);
    assert!(fixture.crew.serves_task(&server));
    assert!(
        !fixture.crew.serves_task("builtin:task/t0001/kabc"),
        "the old scheduler's"
    );
    let admitted = fixture.crew.admits_task_server(fixture.other, &server);
    assert_eq!(admitted.unwrap().0, task);
    assert!(
        fixture
            .crew
            .admits_task_server(fixture.account, &server)
            .is_err()
    );
    assert!(
        fixture
            .crew
            .admits_task_token(&task, &run.spec.tools.token)
            .is_err(),
        "an account's run is not on this computer"
    );
    run.end(End::Exited { detail: "x".into() });
    fixture.until(&task, CrewTaskState::Stopped).await;
    assert!(
        fixture
            .crew
            .admits_task_server(fixture.other, &server)
            .is_err()
    );

    let (task, run) = fixture.playing("Codex").await;
    let token = run.spec.tools.token.clone();
    assert!(fixture.crew.admits_task_token(&task, &token).is_ok());
    assert!(
        run.spec
            .env
            .iter()
            .any(|(name, _)| name == "GIT_AUTHOR_NAME")
    );
    let grant = crate::crew::lead_port::CrewForLead::grant(
        fixture.crew.as_ref(),
        &fixture.goal,
        fixture.account,
        "session",
    );
    assert!(
        fixture
            .crew
            .admits_lead_server(fixture.account, &grant.server)
            .is_ok()
    );
    assert!(
        fixture
            .crew
            .admits_lead_server(fixture.other, &grant.server)
            .is_err()
    );
}
