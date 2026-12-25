//! What had not started of a Codex whose usage runs out goes on with another account's by itself
//! only where the person turned that on (`schedule::next_account`).

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use cm_model::InstanceId;
use cm_proto::{
    CrewCapacity, CrewEventKind, CrewTask, CrewTaskState, CrewWaitReason, TeamMemberRef,
    UpdateCrewProject,
};
use jiff::{SignedDuration, Timestamp};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

use super::codex::{Codexes, later, signed_in, worker};
use super::play::Played;
use super::{Fixture, account, fixture};
use crate::crew::engine::End;

/// Three accounts' Codex, a card each: Lucky's 「Back」, Boss's 「Side」 and Extra's 「Spare」, in
/// that order after the others of the fixture.
struct Three {
    fixture: Fixture,
    codexes: Arc<Codexes>,
    lucky: InstanceId,
    boss: InstanceId,
    extra: InstanceId,
}

impl Three {
    async fn new() -> Self {
        let mut fixture = fixture().await;
        let (lucky, boss) = (fixture.other, fixture.account);
        let repo = fixture.repo.display().to_string();
        let extra = fixture
            .store
            .call(move |store| {
                let now = Timestamp::now();
                let extra = account(store, "Extra");
                let folder = store.folder_by_path(&repo)?.unwrap().folder.id;
                store.grant_folder_access(folder, &[extra], now)?;
                for account in [boss, extra] {
                    store.set_has_codex(account, true, now)?;
                }
                Ok(extra)
            })
            .await
            .unwrap();
        let codexes = Codexes::of(&mut fixture).await;
        for (card, account) in [("Side", boss), ("Spare", extra)] {
            codexes.sign(account, signed_in());
            fixture.add(card, TeamMemberRef::Codex(account), 1).await;
        }
        Self {
            fixture,
            codexes,
            lucky,
            boss,
            extra,
        }
    }

    async fn turn(&self, is_on: bool) {
        self.change(UpdateCrewProject {
            switch_codex_accounts: Some(is_on),
            ..UpdateCrewProject::default()
        })
        .await;
    }

    async fn change(&self, change: UpdateCrewProject) {
        let change = UpdateCrewProject {
            project: self.fixture.project.clone(),
            ..change
        };
        self.fixture.crew.update_project(change).await.unwrap();
    }

    async fn restart(&mut self) {
        self.codexes.serve(&mut self.fixture).await;
    }

    /// All that looks at the members' usage and at what waits did so once.
    async fn looked_at(&self) {
        self.fixture.crew.watch_quota().await;
        self.fixture.crew.check_workers_now().await;
        self.fixture.crew.pass().await;
    }

    /// The account's five hours are read as used so far.
    async fn uses(&self, account: InstanceId, percent: u8) {
        self.codexes.uses(account, percent);
        self.looked_at().await;
    }

    /// The task handed to `member`, and what 駕駛員 is told to do next.
    async fn hands(&self, member: &str) -> (String, String) {
        let item = json!({"title": "Do it", "spec": "All of it.", "member": member});
        let tasks = json!({ "tasks": [item] });
        let answer = self.fixture.lead("start", tasks).await.unwrap();
        let said = |value: &Value| value.as_str().unwrap().to_owned();
        (said(&answer["tasks"][0]["id"]), said(&answer["next"]))
    }

    /// What 駕駛員 is told to do next as it looks at the members.
    async fn looks(&self) -> String {
        let members = self.fixture.lead("members", json!({})).await.unwrap();
        members["next"].as_str().unwrap().to_owned()
    }

    /// What 駕駛員 hears as `run` stops at the usage limit.
    async fn stops(&self, run: Played) -> String {
        self.fixture.read_news().await;
        run.end(at_its_limit());
        for _ in 0..2000 {
            if self.fixture.news().contains("is at its usage limit") {
                return self.fixture.read_news().await;
            }
            // The clock stands still while the store has work.
            self.fixture.store.call(|_| Ok(())).await.unwrap();
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        panic!("it never heard of that: {}", self.fixture.news());
    }

    /// Whose the task is, and what it waits for.
    async fn stands(&self, task: &str) -> (String, Option<CrewWaitReason>) {
        let view = self.fixture.view(task).await;
        (view.member_name, view.wait.map(|wait| wait.reason))
    }

    /// The next run is `task`'s, of `account`'s Codex.
    async fn starts(&self, task: &str, account: InstanceId) -> Played {
        let run = self.fixture.engines.next().await;
        let expected = (task, &TeamMemberRef::Codex(account));
        assert_eq!((run.spec.task.as_str(), &run.spec.worker), expected);
        run
    }
}

fn at_its_limit() -> End {
    End::Limit {
        until: Some(later(60)),
        detail: "You've hit your usage limit.".into(),
    }
}

fn waits(member: &str, reason: CrewWaitReason) -> (String, Option<CrewWaitReason>) {
    (member.to_owned(), Some(reason))
}

fn is_resting(task: &CrewTask) -> bool {
    let wait = task.wait.as_ref();
    wait.is_some_and(|wait| wait.reason == CrewWaitReason::Resting)
}

/// The guard of it all: whatever says that it is used up, however often that is looked at, and
/// whether or not the daemon started again.
#[tokio::test(start_paused = true)]
async fn turned_off_nothing_goes_from_a_used_up_codex_to_another_accounts() {
    for (percent, reason) in [(95, CrewWaitReason::Quota), (100, CrewWaitReason::Resting)] {
        let three = Three::new().await;
        three.uses(three.lucky, percent).await;
        let task = three.fixture.start("Back").await;
        for _ in 0..3 {
            three.looked_at().await;
            assert_eq!(three.stands(&task).await, waits("Back", reason));
            assert!(three.fixture.engines.is_idle().await, "at {percent}%");
        }
        assert!(!three.fixture.news().contains("by itself"));
    }
    let mut three = Three::new().await;
    three.uses(three.lucky, 100).await;
    let task = three.fixture.start("Back").await;
    three.restart().await;
    three.looked_at().await;
    let rests = waits("Back", CrewWaitReason::Resting);
    assert_eq!(three.stands(&task).await, rests, "nor after a restart");
    assert!(three.fixture.engines.is_idle().await);

    // As one of its runs found out.
    let three = Three::new().await;
    let (working, run) = three.fixture.playing("Back").await;
    let waiting = three.fixture.start("Back").await;
    run.end(at_its_limit());
    for task in [&working, &waiting] {
        three.fixture.until_that(task, is_resting).await;
    }
    three.looked_at().await;
    for task in [&working, &waiting] {
        let rests = waits("Back", CrewWaitReason::Resting);
        assert_eq!(three.stands(task).await, rests);
    }
    assert!(three.fixture.engines.is_idle().await);
    assert!(!three.fixture.news().contains("by itself"));
}

#[tokio::test(start_paused = true)]
async fn turned_on_what_did_not_start_goes_to_the_next_and_what_did_stays() {
    let three = Three::new().await;
    three.turn(true).await;
    let fixture = &three.fixture;
    let (working, run) = fixture.playing("Back").await;
    let waiting = fixture.start("Back").await;
    three.looked_at().await;
    let seat = waits("Back", CrewWaitReason::Seat);
    assert_eq!(three.stands(&waiting).await, seat, "its usage is not up");
    fixture.read_news().await;

    run.end(at_its_limit());
    let _next = three.starts(&waiting, three.boss).await;
    let moved = fixture.view(&waiting).await;
    assert_eq!(moved.member_name, "Side");
    assert_eq!(moved.worker_name, "Boss · Codex");
    let stays = fixture
        .until_that(&working, |view| view.wait.is_some())
        .await;
    assert_eq!(stays.member_name, "Back");
    assert_eq!(stays.wait.unwrap().reason, CrewWaitReason::Resting);
    three.looked_at().await;
    assert!(fixture.engines.is_idle().await);

    let news = fixture.read_news().await;
    let line = format!(
        "“Do it” ({waiting}) had not started, and Lucky · Codex (Back) is at its usage limit, \
         so it went to Boss · Codex (Side) by itself."
    );
    assert!(news.contains(&line), "{news}");
    assert_eq!(news.matches("by itself.").count(), 1, "{news}");
    let history = fixture.crew.task_detail(&waiting).await.unwrap().history;
    let moved: Vec<Option<&str>> = history
        .iter()
        .filter(|entry| entry.what == CrewEventKind::Moved)
        .map(|entry| entry.text.as_deref())
        .collect();
    assert_eq!(moved, [Some("Side")]);
}

/// Nothing new starts on one that is nearly used up, so it would never be at its limit.
#[tokio::test(start_paused = true)]
async fn one_nearly_used_up_leaves_what_did_not_start_too() {
    let three = Three::new().await;
    three.uses(three.lucky, 95).await;
    let task = three.fixture.start("Back").await;
    three.looked_at().await;
    let held = waits("Back", CrewWaitReason::Quota);
    assert_eq!(three.stands(&task).await, held);
    assert!(three.fixture.engines.is_idle().await);
    three.fixture.read_news().await;

    // What waits already goes as well, once the person turns it on.
    three.turn(true).await;
    let _run = three.starts(&task, three.boss).await;
    let news = three.fixture.read_news().await;
    let line = "and Lucky · Codex (Back) is close to its usage limit, so it went to";
    assert!(news.contains(line), "{news}");
}

/// Three used up, one after the other, while something else keeps the task from starting: it is
/// with each of them once.
#[tokio::test(start_paused = true)]
async fn a_task_goes_to_each_account_once_and_back_to_none_whose_usage_comes_back() {
    let mut three = Three::new().await;
    let (lucky, boss, extra) = (three.lucky, three.boss, three.extra);
    three
        .change(UpdateCrewProject {
            capacities: Some(vec![CrewCapacity {
                name: "build".into(),
                limit: 1,
            }]),
            switch_codex_accounts: Some(true),
            ..UpdateCrewProject::default()
        })
        .await;
    let builds = json!({"uses": ["build"]});
    three.fixture.start_with("Front", builds.clone()).await;
    let _first = three.fixture.engines.next().await;
    let task = three.fixture.start_with("Back", builds).await;
    three.looked_at().await;
    let waits_for_build = |member| waits(member, CrewWaitReason::Capacity);
    assert_eq!(three.stands(&task).await, waits_for_build("Back"));

    three.uses(lucky, 100).await;
    assert_eq!(three.stands(&task).await, waits_for_build("Side"));
    three.uses(boss, 100).await;
    assert_eq!(three.stands(&task).await, waits_for_build("Spare"));
    three.uses(extra, 100).await;
    let rests = waits("Spare", CrewWaitReason::Resting);
    assert_eq!(three.stands(&task).await, rests, "all three are used up");

    for back in [lucky, boss] {
        three.uses(back, 3).await;
        assert_eq!(three.stands(&task).await, rests);
    }
    three.restart().await;
    three.looked_at().await;
    assert_eq!(three.stands(&task).await, rests, "nor after a restart");
    three.uses(extra, 3).await;
    assert_eq!(three.stands(&task).await, waits_for_build("Spare"));
    let news = three.fixture.read_news().await;
    assert_eq!(news.matches("by itself.").count(), 2, "{news}");
}

#[tokio::test(start_paused = true)]
async fn a_task_goes_only_where_a_seat_is_free() {
    let three = Three::new().await;
    three.turn(true).await;
    let fixture = &three.fixture;
    let (busy, side) = fixture.playing("Side").await;
    three.uses(three.lucky, 100).await;
    let first = fixture.start("Back").await;
    let _spare = three.starts(&first, three.extra).await;
    let second = fixture.start("Back").await;
    three.looked_at().await;
    let rests = waits("Back", CrewWaitReason::Resting);
    assert_eq!(three.stands(&second).await, rests);
    assert!(fixture.engines.is_idle().await);

    let report = json!({"outcome": "succeeded", "summary": "x"});
    fixture.member(&busy, "report", report).await.unwrap();
    side.turn_ended("x").await;
    fixture.until(&busy, CrewTaskState::Done).await;
    side.end(End::Stopped);
    let _run = three.starts(&second, three.boss).await;
}

/// The same is never done for a Claude, whose members wait for their reset as ever.
#[tokio::test(start_paused = true)]
async fn turned_on_a_used_up_claude_keeps_its_tasks() {
    let three = Three::new().await;
    three.turn(true).await;
    let fixture = &three.fixture;
    let other = TeamMemberRef::Account(three.boss);
    fixture.add("Other", other, 1).await;
    let (_, run) = fixture.playing("Front").await;
    let waiting = fixture.start("Front").await;
    run.end(at_its_limit());
    fixture.until_that(&waiting, is_resting).await;
    three.looked_at().await;
    let rests = waits("Front", CrewWaitReason::Resting);
    assert_eq!(three.stands(&waiting).await, rests);
    assert!(fixture.engines.is_idle().await);
    assert!(!fixture.news().contains("by itself."));
}

/// What was chosen for the task goes along; what its card gave it is the new card's to say.
#[tokio::test(start_paused = true)]
async fn what_was_written_for_the_task_goes_along() {
    let three = Three::new().await;
    three.turn(true).await;
    three.uses(three.lucky, 100).await;
    let written = json!({"model": "gpt-5.2-codex", "effort": "high"});
    let task = three.fixture.start_with("Back", written).await;
    let run = three.starts(&task, three.boss).await;
    assert_eq!(run.spec.model.as_deref(), Some("gpt-5.2-codex"));
    assert_eq!(run.spec.effort.as_deref(), Some("high"));
}

/// What 駕駛員 hears of a Codex about to run out names another account's only where the person
/// turned that on: as it stands, no words send work there.
#[tokio::test(start_paused = true)]
async fn the_words_name_another_accounts_codex_only_where_that_is_on() {
    for is_on in [false, true] {
        let three = Three::new().await;
        three.turn(is_on).await;
        let fixture = &three.fixture;
        let codex = TeamMemberRef::Codex(three.lucky);
        let now = Timestamp::now();
        for (ago, percent) in [(20, 30), (10, 40), (0, 50)] {
            let read_at = now - SignedDuration::from_mins(ago);
            three
                .codexes
                .used(three.lucky, percent, later(180), read_at);
            fixture.crew.forecasts_of(&codex.clone().into(), now);
        }
        let (_, _run) = fixture.playing("Back").await;
        fixture.crew.watch_quota().await;
        let news = fixture.read_news().await;
        let runs_out = "Lucky · Codex (Back) runs out of its 5-hour usage";
        assert!(news.contains(runs_out), "{news}");
        assert!(news.contains("Cards with room now: Front"), "{news}");
        for other in ["Side", "Spare"] {
            assert_eq!(news.contains(other), is_on, "{news}");
        }
    }
}

/// Whatever has 駕駛員 give others the work of a used-up Codex says that another account's takes
/// it only as the user says, until the person turned the above on. Moved there, it goes. While
/// none is used up, nothing says so: work is handed out as ever.
#[tokio::test(start_paused = true)]
async fn the_user_says_whether_another_accounts_codex_takes_work_where_that_is_off() {
    const ASK: &str = "To another account's Codex only if the user says so: ask with ask_user";
    const GOES: &str = "Those of a Codex go to another account's Codex by themselves";
    for is_on in [false, true] {
        let three = Three::new().await;
        three.turn(is_on).await;
        let fixture = &three.fixture;
        let asks = |said: &str, whether: bool| {
            assert_eq!(said.contains(ASK), whether, "turned on: {is_on}; {said}");
        };
        asks(&three.looks().await, false);
        let (_, _side) = fixture.playing("Side").await;
        let (_, _spare) = fixture.playing("Spare").await;
        let (_, run) = fixture.playing("Back").await;
        three.uses(three.lucky, 92).await;
        let nearly = fixture.read_news().await;
        assert!(nearly.contains("has used 92% of its 5-hour"), "{nearly}");
        asks(&nearly, !is_on);
        asks(&three.looks().await, !is_on);
        asks(&three.stops(run).await, !is_on);
        asks(&three.looks().await, !is_on);

        let (waiting, next) = three.hands("Back").await;
        assert!(next.contains("Nobody else takes them meanwhile"), "{next}");
        asks(&next, !is_on);
        assert_eq!(next.contains(GOES), is_on, "{next}");
        let moved = json!({"task": waiting, "member": "Side"});
        fixture.lead("move", moved).await.unwrap();
        let seat = waits("Side", CrewWaitReason::Seat);
        assert_eq!(three.stands(&waiting).await, seat);
    }
}

/// Of a Claude nothing says so, nor of a Codex while no other account's is in the project.
#[tokio::test(start_paused = true)]
async fn the_user_is_asked_of_no_other_accounts() {
    const ASK: &str = "only if the user says so";
    let mut alone = fixture().await;
    let codexes = Codexes::of(&mut alone).await;
    codexes.uses(alone.other, 92);
    alone.crew.watch_quota().await;
    let back = worker(&alone, &TeamMemberRef::Codex(alone.other)).await;
    assert!(back.holds_new_starts, "{back:?}");
    let members = alone.lead("members", json!({})).await.unwrap();
    assert!(
        !members["next"].as_str().unwrap().contains(ASK),
        "{members}"
    );

    let three = Three::new().await;
    let other = TeamMemberRef::Account(three.boss);
    three.fixture.add("Other", other, 1).await;
    let (_, run) = three.fixture.playing("Front").await;
    let used_up = three.stops(run).await;
    let ends = "Next: nothing, or move a task that cannot wait.";
    assert!(
        used_up.contains(ends) && !used_up.contains(ASK),
        "{used_up}"
    );
    let members = three.looks().await;
    assert!(!members.contains(ASK), "{members}");
    let (_, next) = three.hands("Front").await;
    let ends = "Nobody else takes them meanwhile, and they go on by themselves then: move what \
                cannot wait. For the others, end your turn.";
    assert!(next.ends_with(ends), "{next}");
}

/// Turned on, a goal goes on with the others' Codex too, so how much they used is read; else
/// nobody asks for it.
#[tokio::test(start_paused = true)]
async fn the_others_usage_is_read_only_where_that_is_on() {
    let three = Three::new().await;
    let (_, _run) = three.fixture.playing("Back").await;
    three.fixture.crew.watch_quota().await;
    assert_eq!(three.codexes.needed(), HashSet::from([three.lucky]));
    three.turn(true).await;
    three.fixture.crew.watch_quota().await;
    let all = [three.lucky, three.boss, three.extra];
    assert_eq!(three.codexes.needed(), HashSet::from(all));
}
