use cm_proto::DeskNotice;
use serde_json::json;

use super::super::card::Lasts;
use super::super::chats::sign_in_id;
use super::super::samples::{
    GOAL, PROJECT, TASK, asked, at, goal, instance, item, post, project, task, thread,
};
use super::*;

fn around<'a>(project: &'a CrewProject, item: &CrewInboxItem) -> Around<'a> {
    Around {
        project,
        goal: Some(goal(json!({}))),
        task: item
            .task
            .is_some()
            .then(|| task(json!({"state": "asking"}))),
        thread: None,
        menu: None,
    }
}

fn shown(item: &CrewInboxItem) -> DeskNotice {
    let project = project();
    card_of(item, &around(&project, item)).unwrap().notice
}

fn labels(notice: &DeskNotice) -> Vec<(&str, bool)> {
    let DeskNoticeBody::Question { questions, .. } = &notice.body else {
        panic!("{:?}", notice.body);
    };
    questions[0]
        .options
        .iter()
        .map(|option| (option.label.as_str(), option.is_recommended))
        .collect()
}

#[test]
fn a_member_s_question_is_answered_on_its_card() {
    let notice = shown(&asked("Which color?", &["Blue", "Red"]));
    assert_eq!(notice.id, format!("crew:question:{TASK}:q1"));
    assert_eq!(notice.group, DeskNoticeGroup::NeedsYou);
    assert_eq!(labels(&notice), [("Blue", false), ("Red", false)]);
    assert_eq!(
        notice.answer,
        Some(DeskNoticeAnswer::CrewQuestion {
            task: TASK.to_owned(),
            question: "q1".to_owned(),
        })
    );
    let source = &notice.source;
    let member = source.member.as_ref().unwrap();
    assert_eq!((member.name.as_str(), member.is_lead), ("Frontend", false));
    assert_eq!(member.card.as_ref().unwrap().member, "m1a2b3");
    assert_eq!(source.project.as_deref(), Some("Editor"));
    assert_eq!(source.goal.as_deref(), Some("Ship 1.0"));
    assert_eq!(source.task.as_deref(), Some("Login page"));
    assert_eq!(
        notice.opens,
        DeskNoticePlace::Goal {
            project: PROJECT.to_owned(),
            goal: GOAL.to_owned(),
            task: Some(TASK.to_owned()),
        }
    );
}

/// Its answer goes into Claude Code's own conversation or terminal.
#[test]
fn what_claude_code_asks_itself_is_answered_there() {
    let project = project();
    let item = asked("Trust this folder?", &[]);
    for kind in ["permission", "plan", "terminal"] {
        let mut around = around(&project, &item);
        around.menu = Some("Trust this folder?".to_owned());
        around.task = Some(task(json!({
            "state": "asking",
            "question": {
                "id": "q1", "text": "", "to": "you", "at": "2026-12-22T09:00:00Z", "kind": kind,
                "reminded": {"minutes": 10, "at": "2026-12-22T09:10:00Z"},
            },
        })));
        let notice = card_of(&item, &around).unwrap().notice;
        assert_eq!(
            notice.body,
            DeskNoticeBody::Terminal {
                menu: Some("Trust this folder?".to_owned()),
            }
        );
        assert_eq!(notice.answer, None);
        assert_eq!(notice.open_for, Some(DeskNoticeOpenFor::AppOnly));
        assert_eq!(
            notice.reminder,
            Some(DeskNoticeReminder::Waited { minutes: 10 })
        );
    }
}

/// An account's Codex has no terminal: what it asks waits on a card in its conversation.
#[test]
fn what_an_accounts_codex_asks_itself_waits_in_its_conversation() {
    let project = project();
    let item = asked("Which port?", &[]);
    for kind in ["permission", "plan", "question"] {
        let mut around = around(&project, &item);
        around.task = Some(task(json!({
            "worker": {"codex": instance()},
            "state": "asking",
            "question": {
                "id": "q1", "text": "", "to": "you", "at": "2026-12-22T09:00:00Z", "kind": kind,
                "reminded": {"minutes": 10, "at": "2026-12-22T09:10:00Z"},
            },
        })));
        let notice = card_of(&item, &around).unwrap().notice;
        assert_eq!(
            notice.body,
            DeskNoticeBody::Waits {
                what: CrewInboxKind::ChatCard,
                text: None,
            },
            "{kind}"
        );
        assert_eq!(notice.answer, None);
        assert_eq!(notice.open_for, Some(DeskNoticeOpenFor::AppOnly));
        assert_eq!(
            notice.reminder,
            Some(DeskNoticeReminder::Waited { minutes: 10 })
        );
    }
}

fn approval_of(more: serde_json::Value) -> DeskNotice {
    let mut change = json!({
        "task": TASK, "id": "q1", "text": "To see it work", "detail": "docker compose up",
        "summary": "Starts two containers",
    });
    change
        .as_object_mut()
        .unwrap()
        .extend(more.as_object().unwrap().clone());
    shown(&item("approval", &format!("approval:{TASK}:q1"), change))
}

#[test]
fn a_member_s_command_shows_whole_with_what_is_said_of_it() {
    let notice = approval_of(json!({
        "passedOn": {"advice": {"approve": true, "note": "Fine"}, "at": "2026-12-22T09:00:00Z"},
    }));
    assert_eq!(
        notice.body,
        DeskNoticeBody::Approval {
            tool: None,
            text: "docker compose up".to_owned(),
            is_cut: false,
            why: Some("To see it work\nStarts two containers".to_owned()),
            advice: Some(CrewAdvice {
                approve: true,
                note: Some("Fine".to_owned()),
            }),
        }
    );
    assert!(notice.can_allow);
    assert_eq!(
        notice.answer,
        Some(DeskNoticeAnswer::CrewApproval {
            task: TASK.to_owned(),
            question: "q1".to_owned(),
        })
    );
}

#[test]
fn a_command_that_is_not_all_there_to_see_is_allowed_in_the_app() {
    for (more, why) in [
        (
            json!({"detail": "x\n".repeat(30)}),
            DeskNoticeOpenFor::TooLong,
        ),
        (
            json!({"detail": "rm\u{200b} -rf a"}),
            DeskNoticeOpenFor::HiddenCharacters,
        ),
        (
            json!({"script": {
                "path": "run.sh", "bytes": 12, "sha256": "ab", "change": "new",
            }}),
            DeskNoticeOpenFor::AppOnly,
        ),
    ] {
        let notice = approval_of(more);
        assert_eq!((notice.can_allow, notice.open_for), (false, Some(why)));
        assert!(notice.answer.is_some(), "it can be refused all the same");
    }
}

#[test]
fn the_lead_s_ask_keeps_its_recommendation_and_its_due_time() {
    let ask = json!({
        "id": "a1", "goal": GOAL, "kind": "question", "text": "Ship today?",
        "options": ["Yes", "No"], "recommended": "No", "at": "2026-12-22T09:00:00Z",
        "due": "2026-12-22T18:00:00Z",
        "reminded": {"stage": "soon", "at": "2026-12-22T17:30:00Z"},
    });
    let item = item(
        "ask",
        "ask:a1",
        json!({
            "id": "a1", "text": "Ship today?", "options": ["Yes", "No"], "recommended": "No",
        }),
    );
    let project = project();
    let mut around = around(&project, &item);
    around.goal = Some(goal(json!({"asks": [ask]})));
    let notice = card_of(&item, &around).unwrap().notice;
    assert_eq!(labels(&notice), [("Yes", false), ("No", true)]);
    assert_eq!(
        notice.reminder,
        Some(DeskNoticeReminder::Due {
            stage: cm_proto::CrewDueStage::Soon,
            due: "2026-12-22T18:00:00Z".parse().unwrap(),
        })
    );
    assert_eq!(
        notice.answer,
        Some(DeskNoticeAnswer::CrewAsk {
            goal: GOAL.to_owned(),
            ask: "a1".to_owned(),
        })
    );
    let lead = notice.source.member.unwrap();
    assert_eq!((lead.name.as_str(), lead.is_lead), ("Pilot", true));
}

#[test]
fn merges_and_hand_ins_are_agreed_to_on_the_card() {
    let merge = shown(&item("merge", &format!("merge:{GOAL}"), json!({})));
    assert_eq!(merge.body, DeskNoticeBody::Merge { into: None });
    assert!(merge.can_allow);
    assert_eq!(
        merge.answer,
        Some(DeskNoticeAnswer::CrewMerge {
            goal: GOAL.to_owned(),
        })
    );
    let hand_in = |command: &str| {
        shown(&item(
            "hand_in",
            &format!("hand_in:{TASK}"),
            json!({"task": TASK, "detail": command}),
        ))
    };
    let notice = hand_in("./hand-in.sh");
    assert!(notice.can_allow);
    assert_eq!(
        notice.answer,
        Some(DeskNoticeAnswer::CrewHandIn {
            task: TASK.to_owned(),
        })
    );
    assert!(!hand_in(&"x".repeat(5000)).can_allow);
}

#[test]
fn a_merge_says_which_branch_it_goes_into() {
    let project = project();
    let item = item("merge", &format!("merge:{GOAL}"), json!({}));
    let mut around = around(&project, &item);
    let landing = json!({"state": "open", "into": "release/1.0", "ahead": 2});
    around.goal = Some(goal(json!({"landing": landing})));
    assert_eq!(
        card_of(&item, &around).unwrap().notice.body,
        DeskNoticeBody::Merge {
            into: Some("release/1.0".to_owned()),
        }
    );
}

#[test]
fn a_thread_shows_the_question_the_answer_goes_to() {
    let member = json!({"kind": "task", "task": TASK, "member": "m1a2b3", "name": "Frontend"});
    let lead = json!({"kind": "lead", "name": "Pilot"});
    let you = json!({"kind": "you"});
    let item = item(
        "thread",
        "thread:h1",
        json!({"task": TASK, "id": "h1", "text": "Which port?"}),
    );
    let project = project();
    let mut around = around(&project, &item);
    around.thread = Some(thread(&[
        post("p1", "question", &member, "Which port?"),
        post("p2", "question", &lead, "The person knows: 80 or 8080?"),
        post("p3", "question", &you, "Why?"),
    ]));
    let notice = card_of(&item, &around).unwrap().notice;
    assert_eq!(notice.id, "crew:thread:h1:p2");
    let DeskNoticeBody::Question { questions, .. } = &notice.body else {
        panic!("{:?}", notice.body);
    };
    assert_eq!(questions[0].text, "The person knows: 80 or 8080?");
    assert!(notice.source.member.as_ref().unwrap().is_lead);
    assert_eq!(
        notice.answer,
        Some(DeskNoticeAnswer::CrewThread {
            goal: GOAL.to_owned(),
            thread: "h1".to_owned(),
        })
    );

    around.thread = Some(thread(&[post("p1", "warning", &member, "It is slow")]));
    let notice = card_of(&item, &around).unwrap().notice;
    assert_eq!(notice.id, "crew:thread:h1");
    assert!(matches!(notice.body, DeskNoticeBody::Waits { .. }));
    assert_eq!(notice.answer, None);
}

#[test]
fn what_has_a_page_of_its_own_opens_there() {
    for (kind, key) in [
        ("lineup", "lineup:l1"),
        ("folder", "folder:t1a2b3"),
        ("lead_menu", "menu:o1a2b3"),
        ("chat_card", "card:o1a2b3"),
        ("new_goal", "new_goal:a1"),
        ("rule", "rule:o1a2b3:r1"),
    ] {
        let notice = shown(&item(kind, key, json!({"text": "Why"})));
        assert!(
            matches!(notice.body, DeskNoticeBody::Waits { .. }),
            "{kind}: {:?}",
            notice.body
        );
        assert_eq!(notice.open_for, Some(DeskNoticeOpenFor::AppOnly));
        assert_eq!((notice.answer, notice.can_allow), (None, false));
    }
}

#[test]
fn a_report_s_line_is_read_or_answered() {
    let item = item(
        "report",
        "report:a2",
        json!({"task": TASK, "id": "a2", "text": "Look at the colors"}),
    );
    let notice = shown(&item);
    assert_eq!(
        notice.body,
        DeskNoticeBody::Report {
            text: "Look at the colors".to_owned(),
        }
    );
    assert_eq!(notice.source.member.unwrap().name, "Frontend");
}

#[test]
fn a_signed_out_account_has_the_account_s_card() {
    let name = json!({"worker": {"account": instance()}, "name": "Work"});
    let signed_out = shown(&item("sign_in", "sign_in:x", json!({"worker": name})));
    assert_eq!(signed_out.id, sign_in_id(instance(), Provider::Claude));
    assert_eq!(signed_out.group, DeskNoticeGroup::Failed);
    let codex = json!({"worker": {"codex": instance()}, "name": "Work · Codex"});
    let signed_out = shown(&item("sign_in", "sign_in:z", json!({"worker": codex})));
    assert_eq!(signed_out.id, sign_in_id(instance(), Provider::Codex));
    assert_eq!(
        signed_out.body,
        DeskNoticeBody::SignInNeeded {
            provider: Provider::Codex,
            chat: None,
        }
    );
    let agent = json!({"worker": {"agent": "a7k2"}, "name": "Codex"});
    let notice = shown(&item("sign_in", "sign_in:y", json!({"worker": agent})));
    assert_eq!(notice.id, "worker:agent:a7k2");
    assert_eq!(notice.source.member.unwrap().name, "Codex");
    assert_eq!(notice.opens, DeskNoticePlace::Lineup);
    let notice = shown(&item("authorize", "authorize:x", json!({"worker": name})));
    assert_eq!(
        notice.body,
        DeskNoticeBody::MemberDown {
            provider: Some(Provider::Claude),
            problem: Some(CrewProblem::NeedsAuthorization),
            text: None,
        }
    );
    assert_eq!(notice.source.account.unwrap().id, instance());
}

#[test]
fn an_account_s_trouble_says_which_of_its_two_it_is_and_a_program_s_does_not() {
    let of = |worker: &TeamMemberRef| {
        let card = trouble(worker, "Work", CrewProblem::CannotStart, None, at());
        let DeskNoticeBody::MemberDown { provider, .. } = card.notice.body else {
            panic!("another card");
        };
        provider
    };
    for (worker, provider) in [
        (TeamMemberRef::Account(instance()), Some(Provider::Claude)),
        (TeamMemberRef::Codex(instance()), Some(Provider::Codex)),
        (TeamMemberRef::Agent("codex".to_owned()), None),
    ] {
        assert_eq!(of(&worker), provider, "{worker:?}");
    }
}

#[test]
fn a_worker_s_trouble_stands_until_it_is_over() {
    let agent = TeamMemberRef::Agent("a7k2".to_owned());
    let card = trouble(
        &agent,
        "Codex",
        CrewProblem::ProgramMissing,
        Some("not found\u{1b}[0m"),
        at(),
    );
    assert_eq!(card.lasts, Lasts::Standing);
    assert_eq!(
        card.notice.body,
        DeskNoticeBody::MemberDown {
            provider: None,
            problem: Some(CrewProblem::ProgramMissing),
            text: Some("not found[0m".to_owned()),
        }
    );
    let projects = [project()];
    assert!(has_member(&projects, &TeamMemberRef::Account(instance())));
    assert!(!has_member(&projects, &agent));
}

fn beside(change: serde_json::Value) -> DeskNotice {
    waiting_task(&task(change), Some(&goal(json!({}))), &project()).notice
}

#[test]
fn a_task_the_queue_has_says_whether_the_queue_merged_it() {
    let at = "2026-12-22T09:10:00Z";
    let left = |hand_in: serde_json::Value| {
        let notice = beside(json!({"state": "done", "next": "you", "handIn": hand_in}));
        assert_eq!(
            (notice.id, notice.at.to_string()),
            (task_id(TASK), at.to_owned())
        );
        assert_eq!(notice.open_for, Some(DeskNoticeOpenFor::AppOnly));
        notice.body
    };
    let waits = |text: Option<&str>| DeskNoticeBody::Waits {
        what: CrewInboxKind::HandIn,
        text: text.map(str::to_owned),
    };
    let by_hand = json!({"state": "queued", "byHand": true, "at": at});
    assert_eq!(left(by_hand), waits(None));
    let merged = json!({"state": "merged", "reason": "Not in main yet.", "at": at});
    assert_eq!(left(merged), waits(Some("Not in main yet.")));
}

#[test]
fn a_task_that_cannot_go_on_says_what_for() {
    let waiting = |wait: serde_json::Value| {
        beside(json!({
            "state": "waiting", "next": "you", "wait": wait,
            "handIn": {
                "state": "rejected", "reason": "A test fails.", "at": "2026-12-22T08:00:00Z",
            },
        }))
    };
    let down = |problem| DeskNoticeBody::MemberDown {
        provider: Some(Provider::Claude),
        problem,
        text: None,
    };
    let folder = waiting(json!({"reason": "folder"}));
    assert_eq!(
        folder.body,
        DeskNoticeBody::Waits {
            what: CrewInboxKind::Folder,
            text: None,
        }
    );
    assert_eq!((folder.id, folder.at), (task_id(TASK), at()));
    assert_eq!(waiting(json!({"reason": "resting"})).body, down(None));

    // What keeps its member from working is the member's card, whoever waits for it.
    let held = waiting(json!({"reason": "resting", "problem": "version_not_allowed"}));
    assert_eq!(held.id, worker_id(&TeamMemberRef::Account(instance())));
    assert_eq!(held.body, down(Some(CrewProblem::VersionNotAllowed)));
    assert_eq!(held.opens, DeskNoticePlace::Lineup);
}

#[test]
fn a_project_without_a_name_is_called_by_its_folder() {
    let mut project = project();
    assert_eq!(project_name(&project), "Editor");
    project.name = None;
    assert_eq!(project_name(&project), "app");
    project.folders = vec!["C:\\work\\site\\".to_owned()];
    assert_eq!(project_name(&project), "site");
}

#[test]
fn what_is_in_sight_of_its_page_is_known() {
    let project = project();
    let question = asked("Which color?", &[]);
    let card = card_of(&question, &around(&project, &question)).unwrap();
    assert_eq!(
        card.about,
        About {
            session: Some("task-session".to_owned()),
            project: Some(PROJECT.to_owned()),
            goal: Some(GOAL.to_owned()),
            ..About::default()
        }
    );
    let item = item("merge", "merge:o1a2b3", json!({}));
    let card = card_of(&item, &around(&project, &item)).unwrap();
    assert_eq!(card.about.session.as_deref(), Some("lead-session"));
}
