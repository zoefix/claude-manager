//! Memory for the leads' Linux, by the rules tasks start by.

use std::sync::Arc;

use cm_model::{InstanceId, Language};

use super::{Fixture, Setup, account, fixture};
use crate::crew::Crew;
use crate::crew::lead_port::CrewForLead;
use crate::team::testing::FakeLinux;
use crate::team::{Linux, Team};

const GIB: u64 = 1 << 30;

struct Computer {
    fixture: Fixture,
    crew: Arc<Crew>,
    linux: Arc<FakeLinux>,
    accounts: Vec<InstanceId>,
}

/// An 18 GB computer with `available` memory, and five accounts whose Linux is off.
async fn computer(available: u64) -> Computer {
    let fixture = fixture().await;
    let linux = FakeLinux::new();
    let accounts = fixture
        .store
        .call(|store| {
            for name in ["Third", "Fourth", "Fifth"] {
                account(store, name);
            }
            store.list_instances()
        })
        .await
        .unwrap();
    let accounts: Vec<InstanceId> = accounts.into_iter().map(|account| account.id).collect();
    linux.stopped.lock().unwrap().extend(&accounts);
    let shown = Arc::clone(&linux) as Arc<dyn Linux>;
    let team = Team::new(
        fixture.store.clone(),
        fixture.events.clone(),
        fixture.root.join("instances"),
        Arc::clone(&shown),
        crate::team::testing::computer(&fixture.root),
        Box::new(|| Language::En),
    );
    let crew = Crew::new(Setup {
        store: fixture.store.clone(),
        events: fixture.events.clone(),
        team,
        linux: shown,
        codex: Arc::new(crate::codex::NoCodex::default()),
        data: fixture.root.clone(),
        language: Box::new(|| Language::En),
    });
    let computer = Computer {
        fixture,
        crew,
        linux,
        accounts,
    };
    computer.has(available);
    computer
}

impl Computer {
    fn has(&self, available: u64) {
        *self.linux.host_memory.lock().unwrap() = Some(crate::team::scheduler::host::HostMemory {
            available,
            total: 18 * GIB,
        });
    }

    fn boot(&self, account: usize) {
        let account = self.accounts[account];
        let mut stopped = self.linux.stopped.lock().unwrap();
        stopped.retain(|stopped| *stopped != account);
    }

    async fn admits(&self, goal: &str, account: usize, is_person: bool) -> bool {
        self.crew
            .admit_lead(goal, self.accounts[account], is_person)
            .await
            .is_none()
    }
}

#[tokio::test]
async fn leads_start_only_as_many_linuxes_as_there_is_memory_for() {
    // 1.8 GiB stay; each Linux takes two at first.
    let computer = computer(8 * GIB).await;
    let mut started = 0;
    for account in 0..5 {
        if computer
            .admits(&format!("o{account}"), account, false)
            .await
        {
            started += 1;
        }
    }
    assert_eq!(started, 3);
    computer.boot(0);
    assert!(
        computer.admits("o0", 0, false).await,
        "one that runs takes nothing new"
    );
}

#[tokio::test]
async fn the_persons_goal_goes_first_and_room_is_kept_for_it() {
    let computer = computer(9 * GIB / 2).await;
    computer.boot(0);
    assert!(computer.admits("onews1", 1, false).await);
    assert!(
        !computer.admits("operson", 2, true).await,
        "0.7 GiB are left"
    );
    computer.has(7 * GIB);
    assert!(
        !computer.admits("onews2", 3, false).await,
        "what came free is the person's"
    );
    assert!(computer.admits("operson", 2, true).await);
    computer.has(18 * GIB);
    assert!(computer.admits("onews2", 3, false).await);
}

#[tokio::test]
async fn the_persons_own_never_waits_for_what_other_programs_hold() {
    let computer = computer(GIB).await;
    assert!(!computer.admits("onews1", 1, false).await);
    assert!(
        computer.admits("operson", 1, true).await,
        "no account's Linux runs"
    );
    computer.boot(0);
    assert!(!computer.admits("operson", 2, true).await);
    assert!(computer.admits("operson", 0, true).await, "it runs already");
}

#[tokio::test]
async fn a_crew_that_was_not_read_says_so() {
    let computer = computer(8 * GIB).await;
    assert!(!computer.crew.is_loaded());
    computer.crew.load().await.unwrap();
    assert!(computer.crew.is_loaded());
    assert!(!CrewForLead::goals(&*computer.crew).is_empty());
    assert!(computer.fixture.crew.is_loaded());
}
