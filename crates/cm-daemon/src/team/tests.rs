//! The agents on this computer and the readings of usage, on a store of their own.
#![cfg(unix)]

use std::path::PathBuf;
use std::sync::Arc;

use cm_model::{Environment, InstanceId, InstanceName, Language, Locale, Resources, Timezone};
use cm_proto::{TeamQuotaState, TeamQuotaWindow};
use cm_store::{CrewMemberRecord, CrewProjectRecord, NewInstanceRecord, Store, TeamWorkerRecord};
use jiff::{SignedDuration, Timestamp};
use serde_json::json;

use super::quota::Reading;
use super::testing::{FakeLinux, computer};
use super::{Linux, Team};
use crate::events::EventBus;
use crate::store_handle::StoreHandle;

pub(crate) struct Fixture {
    _dir: tempfile::TempDir,
    pub(crate) root: PathBuf,
    pub(crate) team: Arc<Team>,
    pub(crate) linux: Arc<FakeLinux>,
    store: StoreHandle,
    lucky: InstanceId,
    other: InstanceId,
}

fn account(store: &mut Store, name: &str) -> InstanceId {
    let id = InstanceId::generate();
    store
        .create_instance(NewInstanceRecord {
            id,
            name: InstanceName::parse(name).unwrap(),
            color: None,
            proxy_id: None,
            environment: Environment {
                timezone: Timezone::utc(),
                locale: Locale::parse("en_US.UTF-8").unwrap(),
            },
            resources: Resources::DEFAULT,
            hardware: cm_model::HardwareProfile::default(),
            share_sessions: false,
            sync_host_sessions: false,
            claude_version: None,
            disk_location: None,
            has_claude: true,
            has_codex: false,
            created_at: Timestamp::UNIX_EPOCH,
        })
        .unwrap();
    id
}

fn team(root: &std::path::Path, store: &StoreHandle, linux: &Arc<FakeLinux>) -> Arc<Team> {
    Team::new(
        store.clone(),
        EventBus::new(),
        root.join("instances"),
        Arc::clone(linux) as Arc<dyn Linux>,
        computer(root),
        Box::new(|| Language::En),
    )
}

pub(crate) async fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let mut store = Store::open_in_memory().unwrap();
    let lucky = account(&mut store, "Lucky");
    let other = account(&mut store, "Other");
    let store = StoreHandle::new(store);
    let linux = FakeLinux::new();
    Fixture {
        team: team(&root, &store, &linux),
        _dir: dir,
        root,
        linux,
        store,
        lucky,
        other,
    }
}

impl Fixture {
    /// Puts `workers` on cards of a project of the crew.
    async fn cards(&self, workers: Vec<TeamWorkerRecord>) {
        let members = workers
            .into_iter()
            .enumerate()
            .map(|(at, worker)| CrewMemberRecord {
                id: format!("maaa{at:02}"),
                name: format!("Card {at}"),
                avatar: "{}".into(),
                worker,
                worker_name: String::new(),
                is_lead: false,
                model: None,
                effort: None,
                tier: None,
                engine: None,
                seats: 1,
                note: None,
                is_held: false,
                template: None,
                held_by: None,
            })
            .collect();
        let project = CrewProjectRecord {
            id: "gaaaaa".into(),
            name: Some("App".into()),
            from_account: None,
            folders: "[]".into(),
            capacities: "[]".into(),
            ask_before_landing: false,
            settings: None,
            members,
            created_at: Timestamp::UNIX_EPOCH,
            updated_at: Timestamp::UNIX_EPOCH,
        };
        self.store
            .call(move |store| store.save_crew_project(&project))
            .await
            .unwrap();
    }
}

fn limited(until: Timestamp) -> Reading {
    Reading {
        used_percent: Some(100),
        resets_at: Some(until),
        is_limited: true,
        observed_at: Timestamp::now(),
    }
}

#[tokio::test]
async fn readings_last_across_a_restart_and_changes_are_told() {
    let fixture = fixture().await;
    let until = Timestamp::now() + SignedDuration::from_hours(48);
    let mut changes = fixture.team.accounts_usage();
    fixture
        .team
        .observe_quota(
            fixture.lucky,
            vec![("seven_day".to_owned(), limited(until))],
        )
        .await;
    assert!(changes.has_changed().unwrap());
    let restarted = team(&fixture.root, &fixture.store, &fixture.linux);
    restarted.load_quota().await;
    let standing = restarted.standing(fixture.lucky);
    assert_eq!(
        standing.limited.map(|(window, _)| window),
        Some(TeamQuotaWindow::Weekly)
    );

    // Read again the same, nothing is told; a person has it try now, and that lasts too.
    changes.mark_unchanged();
    let worker = cm_proto::TeamMemberRef::Account(fixture.lucky);
    fixture.team.lift_readings(&worker).await;
    assert!(changes.has_changed().unwrap());
    assert_eq!(fixture.team.standing(fixture.lucky).limited, None);
    changes.mark_unchanged();
    fixture.team.lift_readings(&worker).await;
    assert!(!changes.has_changed().unwrap(), "nothing was left to lift");
    let restarted = team(&fixture.root, &fixture.store, &fixture.linux);
    restarted.load_quota().await;
    assert_eq!(restarted.standing(fixture.lucky).limited, None);
}

/// What an account whose Claude was taken out read last may come back with it.
#[tokio::test]
async fn readings_of_an_account_without_claude_are_kept_but_count_for_nothing() {
    let fixture = fixture().await;
    let (lucky, other) = (fixture.lucky, fixture.other);
    let until = Timestamp::now() + SignedDuration::from_hours(48);
    for account in [lucky, other] {
        let reading = vec![("seven_day".to_owned(), limited(until))];
        fixture.team.observe_quota(account, reading).await;
    }
    let has_claude = |has_claude: bool| {
        fixture.store.call(move |store| {
            let now = Timestamp::now();
            store.set_has_codex(lucky, true, now)?;
            store.set_has_claude(lucky, has_claude, now)
        })
    };
    let limits = async || {
        let restarted = team(&fixture.root, &fixture.store, &fixture.linux);
        restarted.load_quota().await;
        [lucky, other].map(|account| restarted.standing(account).limited.is_some())
    };
    has_claude(false).await.unwrap();
    assert_eq!(limits().await, [false, true]);
    has_claude(true).await.unwrap();
    assert_eq!(limits().await, [true, true]);
}

#[tokio::test]
async fn only_accounts_on_cards_whose_linux_runs_are_asked_for_their_usage() {
    let fixture = fixture().await;
    let now = Timestamp::now();
    assert!(
        fixture.team.accounts_to_ask(now).await.is_empty(),
        "on no card"
    );
    fixture
        .cards(vec![
            TeamWorkerRecord::Account(fixture.lucky),
            TeamWorkerRecord::Account(fixture.other),
        ])
        .await;
    fixture.linux.stopped.lock().unwrap().push(fixture.other);
    assert_eq!(
        fixture.team.accounts_to_ask(now).await,
        [fixture.lucky],
        "not Other, whose Linux does not run"
    );
    assert!(
        fixture.team.accounts_to_ask(now).await.is_empty(),
        "not again within ten minutes"
    );
    let report = json!({
        "type": "assistant",
        "message": {"content": [{"type": "text", "text": "Current session ..."}]},
        "usage_report": {"rate_limits": {"limits": [
            {"kind": "session", "group": "session", "percent": 41, "resets_at": (now + SignedDuration::from_hours(3)).to_string(), "severity": "normal", "is_active": true},
            {"kind": "weekly_all", "group": "weekly", "percent": 96, "resets_at": (now + SignedDuration::from_hours(80)).to_string(), "severity": "warning", "is_active": false},
        ]}},
    });
    fixture
        .linux
        .usage
        .lock()
        .unwrap()
        .insert(fixture.lucky, format!("{report}\n"));
    fixture.team.ask_usage(fixture.lucky).await;
    let standing = fixture.team.standing(fixture.lucky);
    assert_eq!(standing.windows.len(), 2);
    assert_eq!(standing.windows[0].used_percent, Some(41));
    assert_eq!(standing.state(), TeamQuotaState::NearlyFull);
    assert_eq!(
        fixture.linux.usage_asked.lock().unwrap().as_slice(),
        [fixture.lucky]
    );
}

#[tokio::test]
async fn usage_lists_a_models_weekly_window_by_the_name_it_gives() {
    let fixture = fixture().await;
    let now = Timestamp::now();
    let resets_at = now + SignedDuration::from_hours(80);
    let report = json!({
        "type": "assistant",
        "message": {"content": [{"type": "text", "text": "Current week ..."}]},
        "usage_report": {"rate_limits": {"limits": [
            {"kind": "weekly_all", "percent": 40, "resets_at": resets_at.to_string()},
            {"kind": "weekly_scoped", "percent": 100, "resets_at": resets_at.to_string(),
             "scope": {"model": {"display_name": "Sonnet only"}}},
        ]}},
    });
    fixture
        .linux
        .usage
        .lock()
        .unwrap()
        .insert(fixture.lucky, format!("{report}\n"));
    fixture.team.ask_usage(fixture.lucky).await;
    let standing = fixture.team.standing(fixture.lucky);
    let named = &standing.windows[1];
    assert_eq!(named.name.as_deref(), Some("Sonnet only"));
    assert_eq!(named.minutes, Some(10_080));
    assert!(named.is_limited);
    assert_eq!(
        standing.state(),
        TeamQuotaState::Available,
        "Sonnet's own window holds back Sonnet's runs only"
    );
    // Claude Code's own event names the same window: one reading, not two.
    fixture
        .team
        .observe_quota(
            fixture.lucky,
            vec![("seven_day_sonnet".to_owned(), limited(resets_at))],
        )
        .await;
    assert_eq!(fixture.team.standing(fixture.lucky).windows.len(), 2);
}
