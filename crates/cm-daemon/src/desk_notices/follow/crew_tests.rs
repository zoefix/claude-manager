use std::collections::BTreeMap;
use std::sync::Mutex;
use std::time::Duration;

use cm_proto::{
    CrewInboxItem, DeskNoticeBody, DeskNoticeGroup, DeskNoticeOpenFor, DeskNoticeReminder,
    DeskNotices, Removed,
};
use serde_json::{Value, json};
use tokio::sync::broadcast;

use super::super::member;
use super::super::testing::{Watched, ids, last_left, only};
use super::*;
use crate::desk_notices::samples::{
    GOAL, PROJECT, TASK, asked, chat, counts, glance, goal, instance, item, post, project, task,
    thread, worker,
};

const SECOND: Duration = Duration::from_secs(1);
const FIVE: Duration = Duration::from_secs(5);

/// 協作 as the tests have it.
struct Crew {
    is_there: Mutex<bool>,
    goal: Mutex<CrewGoal>,
    task: Mutex<CrewTask>,
    /// The goal's further tasks.
    others: Mutex<Vec<CrewTask>>,
    items: Mutex<Vec<CrewInboxItem>>,
    /// Workers that cannot work, or only try again.
    down: Mutex<HashSet<TeamMemberRef>>,
    thread: Mutex<Option<CrewThread>>,
    is_watching: Mutex<bool>,
    lead: Mutex<Glance>,
}

impl Source for Crew {
    fn projects(&self) -> Vec<CrewProject> {
        let is_there = *self.is_there.lock().unwrap();
        is_there.then(project).into_iter().collect()
    }

    fn goals(&self, _: &str) -> Vec<CrewGoal> {
        vec![self.goal.lock().unwrap().clone()]
    }

    fn goal(&self, goal: &str) -> Option<CrewGoal> {
        Some(self.goal.lock().unwrap().clone()).filter(|found| found.id == goal)
    }

    fn task(&self, task: &str) -> Option<CrewTask> {
        Some(self.task.lock().unwrap().clone()).filter(|found| found.id == task)
    }

    fn goal_of(&self, chat: &ChatRef) -> Option<String> {
        (chat.session == "lead-session").then(|| GOAL.to_owned())
    }

    fn beside_inbox(&self, _: &str) -> Vec<CrewTask> {
        let mut tasks = self.others.lock().unwrap().clone();
        tasks.push(self.task.lock().unwrap().clone());
        tasks.retain(|task| task.next == CrewNext::You);
        tasks
    }

    fn workers_down(&self) -> HashSet<TeamMemberRef> {
        self.down.lock().unwrap().clone()
    }

    async fn inbox(&self, project: &str) -> Option<CrewInbox> {
        self.is_there.lock().unwrap().then(|| CrewInbox {
            project: project.to_owned(),
            items: self.items.lock().unwrap().clone(),
        })
    }

    async fn thread(&self, _: &str) -> Option<CrewThread> {
        self.thread.lock().unwrap().clone()
    }

    async fn is_watching(&self, _: &CrewGoal) -> bool {
        *self.is_watching.lock().unwrap()
    }

    async fn glance(&self, _: &ChatRef) -> Option<Glance> {
        Some(self.lead.lock().unwrap().clone())
    }
}

struct Kit {
    source: Arc<Crew>,
    watched: Watched,
    events: broadcast::Sender<Event>,
    answered: broadcast::Sender<String>,
    seen: broadcast::Sender<ChatRef>,
}

impl Kit {
    /// `items` wait as the daemon starts, in a goal with `counts`.
    fn start(counts: Value, items: Vec<CrewInboxItem>) -> Self {
        let mut lead = glance("lead-session", ConversationState::Idle);
        lead.status.is_unseen = true;
        lead.last_lines = Some("All done.".to_owned());
        let source = Arc::new(Crew {
            is_there: Mutex::new(true),
            goal: Mutex::new(goal(json!({"counts": counts}))),
            task: Mutex::new(task(json!({"state": "asking"}))),
            others: Mutex::new(Vec::new()),
            items: Mutex::new(items),
            down: Mutex::new(HashSet::new()),
            thread: Mutex::new(None),
            is_watching: Mutex::new(false),
            lead: Mutex::new(lead),
        });
        let watched = Watched::new();
        let events = broadcast::channel(64).0;
        let (answered, seen) = (broadcast::channel(8).0, broadcast::channel(8).0);
        let heard = Heard {
            events: events.subscribe(),
            answered: answered.subscribe(),
            seen: seen.subscribe(),
        };
        tokio::spawn(run(
            Arc::clone(&source),
            Arc::clone(&watched.window),
            heard,
            watched.shutdown.clone(),
        ));
        Self {
            source,
            watched,
            events,
            answered,
            seen,
        }
    }

    fn tell(&self, event: Event) {
        self.events.send(event).unwrap();
    }

    fn waits(&self, items: Vec<CrewInboxItem>) {
        self.source.items.lock().unwrap().clone_from(&items);
        self.tell(Event::CrewInbox(Box::new(CrewInbox {
            project: PROJECT.to_owned(),
            items,
        })));
    }

    fn goal_is(&self, change: Value) {
        let goal = goal(change);
        *self.source.goal.lock().unwrap() = goal.clone();
        self.tell(Event::CrewGoal(Box::new(goal)));
    }

    /// The questions a member asked the person in one thread.
    fn thread_asks(&self, questions: &[(&str, &str)]) {
        let member = json!({"kind": "task", "task": TASK, "name": "Frontend"});
        let posts: Vec<Value> = questions
            .iter()
            .map(|(id, text)| post(id, "question", &member, text))
            .collect();
        *self.source.thread.lock().unwrap() = Some(thread(&posts));
        self.waits(vec![item("thread", "thread:h1", json!({"id": "h1"}))]);
    }

    fn task_is(&self, change: Value) {
        let task = task(change);
        *self.source.task.lock().unwrap() = task.clone();
        self.tell(Event::CrewTask(Box::new(task)));
    }

    fn others_are(&self, tasks: Vec<CrewTask>) {
        self.source.others.lock().unwrap().clone_from(&tasks);
        for task in tasks {
            self.tell(Event::CrewTask(Box::new(task)));
        }
    }

    async fn after(&self, time: Duration) -> DeskNotices {
        self.watched.after(time).await
    }

    async fn now(&self) -> DeskNotices {
        self.watched.now().await
    }
}

fn question() -> CrewInboxItem {
    asked("Which color?", &["Blue", "Red"])
}

#[tokio::test(start_paused = true)]
async fn a_member_s_question_shows_after_five_seconds_until_it_is_answered() {
    let mut kit = Kit::start(counts(0, 1, 0), Vec::new());
    kit.waits(vec![question()]);
    assert!(kit.after(SECOND * 4).await.notices.is_empty());
    let list = kit.after(SECOND * 2).await;
    let notice = only(&list);
    assert_eq!(notice.group, DeskNoticeGroup::NeedsYou);
    assert_eq!(notice.brief.who, "Frontend");
    assert_eq!(kit.watched.told(), [list]);

    kit.task_is(json!({"state": "working"}));
    kit.waits(Vec::new());
    let list = kit.now().await;
    assert!(list.notices.is_empty());
    assert_eq!(last_left(&list), Some(DeskNoticeEnd::Answered));
}

#[tokio::test(start_paused = true)]
async fn answered_within_five_seconds_it_never_shows() {
    let mut kit = Kit::start(counts(0, 1, 0), Vec::new());
    kit.waits(vec![question()]);
    kit.after(SECOND * 3).await;
    kit.waits(Vec::new());
    kit.after(FIVE * 4).await;
    assert_eq!(kit.watched.told(), []);
}

/// What waited before the daemon started waits still: the app may have been closed all day.
#[tokio::test(start_paused = true)]
async fn what_waits_as_the_daemon_starts_is_told() {
    let kit = Kit::start(counts(1, 0, 0), vec![question()]);
    assert_eq!(kit.after(FIVE + SECOND).await.notices.len(), 1);
}

/// What waits is kept whoever is signed in; its cards are for someone who is.
#[tokio::test(start_paused = true)]
async fn its_cards_leave_as_the_person_signs_out_and_wait_for_whoever_signs_in() {
    let mut kit = Kit::start(counts(1, 0, 0), vec![question()]);
    let someone = Some(Some("u1".to_owned()));
    let mut signed_in = member::Follower::new(Arc::clone(&kit.watched.window), someone.clone());
    assert_eq!(kit.after(FIVE + SECOND).await.notices.len(), 1);
    signed_in.hear(None);
    assert!(kit.now().await.notices.is_empty());
    kit.watched.told();

    let merge = item("merge", "merge:o1a2b3", json!({}));
    kit.waits(vec![question(), merge]);
    kit.after(FIVE * 4).await;
    assert_eq!(kit.watched.told(), []);
    signed_in.hear(someone);
    assert_eq!(kit.now().await.notices.len(), 2);
}

#[tokio::test(start_paused = true)]
async fn a_question_that_was_stopped_was_not_answered() {
    let kit = Kit::start(counts(1, 0, 0), vec![question()]);
    kit.after(FIVE + SECOND).await;
    kit.task_is(json!({"state": "stopped"}));
    kit.waits(Vec::new());
    assert_eq!(last_left(&kit.now().await), Some(DeskNoticeEnd::Over));
}

#[tokio::test(start_paused = true)]
async fn what_became_of_each_kind_is_told_from_the_goal() {
    let merge = || item("merge", "merge:o1a2b3", json!({}));
    let ask = || item("ask", "ask:a1", json!({"id": "a1", "text": "Ship?"}));
    let landing = json!({"state": "landing", "into": "main", "ahead": 1});
    for (item, after, why) in [
        (
            merge(),
            json!({"landing": landing}),
            DeskNoticeEnd::Answered,
        ),
        (merge(), json!({}), DeskNoticeEnd::Over),
        (ask(), json!({}), DeskNoticeEnd::Answered),
        (ask(), json!({"isArchived": true}), DeskNoticeEnd::Over),
    ] {
        let kit = Kit::start(counts(1, 0, 0), vec![item]);
        assert_eq!(kit.after(FIVE + SECOND).await.notices.len(), 1);
        *kit.source.goal.lock().unwrap() = goal(after);
        kit.waits(Vec::new());
        assert_eq!(last_left(&kit.now().await), Some(why));
    }
}

#[tokio::test(start_paused = true)]
async fn a_project_that_goes_takes_its_cards_along() {
    let kit = Kit::start(counts(1, 0, 0), vec![question()]);
    assert_eq!(kit.after(FIVE + SECOND).await.notices.len(), 1);
    *kit.source.is_there.lock().unwrap() = false;
    kit.tell(Event::CrewProjectRemoved(Removed {
        id: PROJECT.to_owned(),
    }));
    let list = kit.now().await;
    assert!(list.notices.is_empty());
    assert_eq!(last_left(&list), Some(DeskNoticeEnd::Over));
}

/// Words begun for one question, or its having been put away, are not the next one's.
#[tokio::test(start_paused = true)]
async fn the_next_question_of_a_thread_has_a_card_of_its_own() {
    for (is_put_away, why) in [(false, DeskNoticeEnd::Over), (true, DeskNoticeEnd::PutAway)] {
        let kit = Kit::start(counts(1, 0, 0), Vec::new());
        kit.thread_asks(&[("p1", "Port 80?")]);
        let list = kit.after(FIVE + SECOND).await;
        let first = only(&list).id.clone();
        if is_put_away {
            kit.watched.window.dismiss(std::slice::from_ref(&first));
        }
        kit.thread_asks(&[("p1", "Port 80?"), ("p2", "And TLS?")]);
        let list = kit.now().await;
        assert!(list.notices.is_empty());
        let left = list.left.last().unwrap();
        assert_eq!((&left.id, left.why), (&first, why));

        let list = kit.after(FIVE + SECOND).await;
        let next = only(&list);
        assert_ne!(next.id, first);
        let DeskNoticeBody::Question { questions, .. } = &next.body else {
            panic!("{:?}", next.body);
        };
        assert_eq!(questions[0].text, "And TLS?");
    }
}

/// The project's queue has it, and nothing here can take it further.
#[tokio::test(start_paused = true)]
async fn a_task_that_waits_beside_the_inbox_has_a_card_until_it_does_not() {
    let kit = Kit::start(counts(0, 0, 0), Vec::new());
    kit.now().await;
    let handed_in = |next: &str, reason: Option<&str>| {
        json!({
            "state": "done", "next": next,
            "handIn": {"state": "merged", "at": "2026-12-22T09:00:00Z", "reason": reason},
        })
    };
    kit.task_is(handed_in("itself", None));
    assert!(kit.after(FIVE + SECOND).await.notices.is_empty());

    kit.task_is(handed_in("you", Some("It is not in main yet.")));
    assert!(kit.after(SECOND * 4).await.notices.is_empty());
    let list = kit.after(SECOND * 2).await;
    let notice = only(&list);
    assert_eq!(notice.group, DeskNoticeGroup::NeedsYou);
    assert_eq!(notice.brief.who, "Frontend");
    assert_eq!(
        notice.body,
        DeskNoticeBody::Waits {
            what: CrewInboxKind::HandIn,
            text: Some("It is not in main yet.".to_owned()),
        }
    );
    assert_eq!(notice.open_for, Some(DeskNoticeOpenFor::AppOnly));
    assert_eq!((&notice.answer, notice.can_allow), (&None, false));
    assert_eq!(
        notice.opens,
        DeskNoticePlace::Goal {
            project: PROJECT.to_owned(),
            goal: GOAL.to_owned(),
            task: Some(TASK.to_owned()),
        }
    );

    kit.task_is(handed_in("itself", None));
    let list = kit.now().await;
    assert!(list.notices.is_empty());
    assert_eq!(last_left(&list), Some(DeskNoticeEnd::Over));
}

/// Three tasks of one member: `t3` waits as long as `t2`, and `t1` came after them.
fn three(state: &str, more: &Value) -> Vec<CrewTask> {
    [("t3", "09:00"), ("t2", "09:00"), ("t1", "09:05")]
        .map(|(id, time)| {
            let mut change = json!({
                "id": id, "state": state, "next": "you", "since": format!("2026-12-22T{time}:00Z"),
            });
            for (key, value) in more.as_object().unwrap() {
                change[key] = value.clone();
            }
            task(change)
        })
        .into()
}

/// It is the member's own card, which comes by itself only if it could work while the daemon ran.
#[tokio::test(start_paused = true)]
async fn a_member_that_cannot_work_is_one_card_however_many_tasks_wait_for_it() {
    let resting = json!({"wait": {"reason": "resting", "problem": "version_not_allowed"}});
    let kit = Kit::start(counts(3, 0, 0), Vec::new());
    kit.others_are(three("waiting", &resting));
    let list = kit.after(FIVE + SECOND).await;
    let its_own = crew::worker_id(&TeamMemberRef::Account(instance()));
    assert_eq!(ids(&list), [its_own.as_str()]);

    let mut all = three("waiting", &resting);
    all.push(task(json!({
        "id": "t4", "state": "waiting", "next": "you", "wait": {"reason": "resting"},
        "worker": {"agent": "a0001"},
    })));
    kit.others_are(all);
    let list = kit.after(FIVE + SECOND).await;
    assert_eq!(list.notices.len(), 2, "another member is another thing");
}

#[tokio::test(start_paused = true)]
async fn each_task_its_queue_leaves_to_the_person_has_a_card() {
    let by_hand = json!({"handIn": {
        "state": "queued", "byHand": true, "at": "2026-12-22T09:10:00Z",
    }});
    let kit = Kit::start(counts(3, 0, 0), Vec::new());
    kit.others_are(three("done", &by_hand));
    let list = kit.after(FIVE + SECOND).await;
    assert_eq!(list.notices.len(), 3);
}

/// The two reminders that used to be system notifications.
#[tokio::test(start_paused = true)]
async fn a_reminder_brings_back_what_was_put_away() {
    let kit = Kit::start(counts(1, 0, 0), vec![question()]);
    let list = kit.after(FIVE + SECOND).await;
    kit.watched
        .window
        .dismiss(std::slice::from_ref(&list.notices[0].id));
    assert!(kit.after(FIVE).await.notices.is_empty());

    kit.task_is(json!({
        "state": "asking",
        "question": {
            "id": "q1", "text": "", "to": "you", "at": "2026-12-22T09:00:00Z",
            "kind": "terminal", "reminded": {"minutes": 10, "at": "2026-12-22T09:10:00Z"},
        },
    }));
    let mut notice = Notice::new(NoticeCode::CrewTerminalWaits, None);
    notice.params = BTreeMap::from(
        [
            ("project", PROJECT),
            ("task", TASK),
            ("question", "q1"),
            ("menu", "Trust this folder?"),
        ]
        .map(|(key, value)| (key.to_owned(), value.to_owned())),
    );
    kit.tell(Event::Notice(notice));
    let list = kit.now().await;
    let notice = only(&list);
    assert_eq!(
        notice.reminder,
        Some(DeskNoticeReminder::Waited { minutes: 10 })
    );
    assert_eq!(
        notice.body,
        DeskNoticeBody::Terminal {
            menu: Some("Trust this folder?".to_owned()),
        }
    );
}

#[tokio::test(start_paused = true)]
async fn a_goal_that_ends_unseen_is_told_with_its_last_words() {
    let kit = Kit::start(counts(0, 1, 2), Vec::new());
    kit.now().await;
    kit.goal_is(json!({"counts": counts(0, 0, 3)}));
    assert!(
        kit.after(SECOND).await.notices.is_empty(),
        "they may see it yet"
    );
    let list = kit.after(SECOND * 2).await;
    let notice = only(&list);
    assert_eq!(notice.group, DeskNoticeGroup::Finished);
    assert_eq!(
        notice.body,
        DeskNoticeBody::GoalFinished {
            tasks: 3,
            text: Some("All done.".to_owned()),
        }
    );
    kit.seen.send(chat("lead-session")).unwrap();
    let list = kit.now().await;
    assert!(list.notices.is_empty());
    assert_eq!(last_left(&list), Some(DeskNoticeEnd::Seen));
    kit.goal_is(json!({"counts": counts(0, 0, 3)}));
    assert!(kit.after(FIVE).await.notices.is_empty(), "once");
}

#[tokio::test(start_paused = true)]
async fn an_end_the_person_saw_or_that_only_waits_is_not_told() {
    let mut seen = Kit::start(counts(0, 1, 2), Vec::new());
    seen.source.lead.lock().unwrap().status.is_unseen = false;
    seen.now().await;
    seen.goal_is(json!({"counts": counts(0, 0, 3)}));
    seen.after(FIVE).await;
    assert_eq!(seen.watched.told(), []);

    let kit = Kit::start(counts(0, 1, 2), Vec::new());
    *kit.source.is_watching.lock().unwrap() = true;
    kit.now().await;
    kit.goal_is(json!({"counts": counts(0, 0, 3)}));
    assert!(kit.after(FIVE).await.notices.is_empty());
    *kit.source.is_watching.lock().unwrap() = false;
    kit.goal_is(json!({"counts": counts(0, 0, 3)}));
    assert_eq!(
        kit.after(FIVE).await.notices.len(),
        1,
        "what it waited for came"
    );
}

#[tokio::test(start_paused = true)]
async fn a_lead_s_answer_is_told_unless_the_goal_s_end_says_more() {
    let kit = Kit::start(counts(0, 1, 2), Vec::new());
    kit.now().await;
    kit.answered.send(GOAL.to_owned()).unwrap();
    let list = kit.after(SECOND * 3).await;
    assert_eq!(
        only(&list).body,
        DeskNoticeBody::LeadReplied {
            text: Some("All done.".to_owned()),
        }
    );
    kit.goal_is(json!({"counts": counts(0, 0, 3)}));
    kit.answered.send(GOAL.to_owned()).unwrap();
    let list = kit.after(SECOND * 3).await;
    assert!(matches!(
        only(&list).body,
        DeskNoticeBody::GoalFinished { .. }
    ));
}

#[tokio::test(start_paused = true)]
async fn landing_with_the_person_s_yes_brings_no_card_after() {
    let merge = item("merge", "merge:o1a2b3", json!({}));
    let kit = Kit::start(counts(1, 0, 3), vec![merge]);
    assert_eq!(kit.after(FIVE + SECOND).await.notices.len(), 1);
    kit.waits(Vec::new());
    let landed = json!({"state": "landed", "into": "main", "ahead": 0});
    kit.goal_is(json!({"counts": counts(0, 0, 3), "landing": landed}));
    let list = kit.after(FIVE).await;
    assert!(list.notices.is_empty());
    assert_eq!(last_left(&list), Some(DeskNoticeEnd::Answered));
}

#[tokio::test(start_paused = true)]
async fn only_a_member_that_comes_to_be_unable_to_work_is_news() {
    let kit = Kit::start(counts(0, 1, 0), Vec::new());
    let down = || worker("unavailable", Some("cannot_start"));
    kit.tell(Event::CrewWorkers(vec![down()]));
    assert!(
        kit.after(FIVE + SECOND).await.notices.is_empty(),
        "it was so before"
    );
    kit.tell(Event::CrewWorkers(vec![worker("ready", None)]));
    kit.tell(Event::CrewWorkers(vec![down()]));
    let list = kit.after(FIVE + SECOND).await;
    let notice = only(&list);
    assert_eq!(notice.group, DeskNoticeGroup::Failed);
    assert_eq!(notice.brief.what, "can’t start Claude");
    kit.tell(Event::CrewWorkers(vec![down()]));
    assert_eq!(kit.now().await, list, "it still is");
    kit.tell(Event::CrewWorkers(vec![worker("ready", None)]));
    let list = kit.now().await;
    assert!(list.notices.is_empty());
    assert_eq!(last_left(&list), Some(DeskNoticeEnd::Over));
}

/// Now and then its tasks try again: that alone does not say that it can work.
#[tokio::test(start_paused = true)]
async fn a_member_whose_tasks_only_try_again_keeps_its_card() {
    let mut kit = Kit::start(counts(0, 1, 0), Vec::new());
    let down = || worker("unavailable", Some("version_not_allowed"));
    kit.tell(Event::CrewWorkers(vec![worker("ready", None)]));
    kit.tell(Event::CrewWorkers(vec![down()]));
    let list = kit.after(FIVE + SECOND).await;
    kit.watched
        .window
        .dismiss(std::slice::from_ref(&only(&list).id));
    kit.watched.told();

    let its_own = TeamMemberRef::Account(instance());
    kit.source.down.lock().unwrap().insert(its_own);
    for _ in 0..3 {
        kit.tell(Event::CrewWorkers(vec![worker("working", None)]));
        kit.after(SECOND * 30).await;
        kit.tell(Event::CrewWorkers(vec![down()]));
        kit.after(SECOND * 60).await;
    }
    assert_eq!(kit.watched.told(), [], "it was put away");

    // It works after all, and nobody has to say so.
    kit.tell(Event::CrewWorkers(vec![worker("working", None)]));
    kit.after(SECOND * 150).await;
    kit.tell(Event::CrewWorkers(vec![down()]));
    let list = kit.after(FIVE + SECOND).await;
    assert_eq!(list.notices.len(), 1, "it is another time");
}

#[tokio::test(start_paused = true)]
async fn a_member_that_is_let_go_takes_its_card_along() {
    let kit = Kit::start(counts(0, 1, 0), Vec::new());
    kit.tell(Event::CrewWorkers(vec![worker("ready", None)]));
    let down = worker("unavailable", Some("cannot_start"));
    kit.tell(Event::CrewWorkers(vec![down]));
    assert_eq!(kit.after(FIVE + SECOND).await.notices.len(), 1);
    *kit.source.is_there.lock().unwrap() = false;
    kit.tell(Event::CrewProjectRemoved(Removed {
        id: PROJECT.to_owned(),
    }));
    let list = kit.now().await;
    assert!(list.notices.is_empty());
    assert_eq!(last_left(&list), Some(DeskNoticeEnd::Over));
}

/// What was put away is kept for the next daemon. The one thing ended while none ran, and the
/// other waits still.
#[tokio::test(start_paused = true)]
async fn what_ended_while_no_daemon_ran_is_news_when_it_comes_again() {
    let merge = || item("merge", "merge:o1a2b3", json!({}));
    let kit = Kit::start(counts(1, 0, 0), vec![merge()]);
    kit.watched.window.change(|stack, at| {
        for id in ["crew:merge:o1a2b3", "crew:menu:o1a2b3"] {
            stack.put_away.add(id, None, at.wall);
        }
    });
    let list = kit.after(KNOWN_AFTER + SECOND).await;
    assert!(list.notices.is_empty(), "it was put away");

    let menu = item("lead_menu", "menu:o1a2b3", json!({}));
    kit.waits(vec![merge(), menu]);
    let list = kit.after(FIVE + SECOND).await;
    assert_eq!(ids(&list), ["crew:menu:o1a2b3"]);
}

/// Its first card may be slow to come: a menu is read off a terminal.
#[tokio::test(start_paused = true)]
async fn what_was_put_away_and_is_found_late_after_a_start_stays_so() {
    let kit = Kit::start(counts(1, 0, 0), Vec::new());
    kit.watched.window.change(|stack, at| {
        stack.put_away.add("crew:menu:o1a2b3", None, at.wall);
    });
    kit.after(KNOWN_AFTER - SECOND * 30).await;
    let menu = item("lead_menu", "menu:o1a2b3", json!({}));
    kit.waits(vec![menu]);
    let list = kit.after(KNOWN_AFTER).await;
    assert!(list.notices.is_empty());
}

#[tokio::test(start_paused = true)]
async fn many_at_once_are_read_once() {
    let mut kit = Kit::start(counts(0, 1, 0), Vec::new());
    kit.now().await;
    for number in 0..40 {
        let items = (0..=number)
            .map(|number| {
                let key = format!("ask:a{number:02}");
                item(
                    "ask",
                    &key,
                    json!({"id": format!("a{number:02}"), "text": "Ship?"}),
                )
            })
            .collect();
        kit.waits(items);
    }
    let list = kit.after(FIVE + SECOND).await;
    assert_eq!(list.notices.len(), 40);
    assert!(kit.watched.told().len() <= 2);
}
