//! Sign-ins whose quota is nearly used up (`docs/crew.md`〈額度〉): nothing new starts on them,
//! and 駕駛員 and the person are warned at 90 % and 95 % of a window, once for each of its resets.
//! "Start anyway" (`crew.endRest`) lets a sign-in go until that reset.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use cm_model::{InstanceId, Provider};
use cm_proto::{
    CrewTaskState, Event, InstanceQuota, Notice, NoticeCode, QuotaWindow, TeamMemberRef,
    TeamQuotaReading, TeamQuotaWindow,
};
use jiff::{SignedDuration, Timestamp};

use super::SignIn;
use crate::crew::lead_port::LeadUsage;
use crate::crew::news::News;
use crate::crew::{Crew, State};
use crate::team::quota::book::nearly_full_at;

/// The levels a window is warned at, highest first.
const LEVELS: [u8; 2] = [95, 90];
/// Resets this close are one: sources round them differently.
const SAME_RESET: SignedDuration = SignedDuration::from_mins(5);
/// How long an undated reading of a second sign-in counts, as the others' do.
const UNDATED: SignedDuration = SignedDuration::from_mins(30);

#[derive(Default)]
pub(super) struct Holds {
    /// Until when each is held; `None` inside while its reset is unknown.
    held: HashMap<SignIn, Option<Timestamp>>,
    /// One look at a time, so that nobody is warned twice.
    looking: Arc<tokio::sync::Mutex<()>>,
}

impl Holds {
    /// `Some` while new starts on `sign_in` are held: until when, as far as known.
    pub(super) fn of(&self, sign_in: &SignIn) -> Option<Option<Timestamp>> {
        self.held.get(sign_in).copied()
    }

    /// Whether new starts on `sign_in` or on one of its model families are held.
    pub(super) fn holds_any(&self, sign_in: &SignIn) -> bool {
        self.held.keys().any(|held| held.base() == *sign_in)
    }

    /// The model families of `worker` held now.
    pub(super) fn families_of(&self, worker: &TeamMemberRef) -> Vec<SignIn> {
        self.held
            .keys()
            .filter(|held| held.worker == *worker && held.family.is_some())
            .cloned()
            .collect()
    }
}

/// How much of one window a sign-in has used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Used {
    window: TeamQuotaWindow,
    percent: u8,
    resets_at: Option<Timestamp>,
}

impl Used {
    fn is_nearly_full(&self) -> bool {
        self.percent >= nearly_full_at(self.window)
    }

    /// The word kept and told for its window.
    fn word(&self) -> &'static str {
        match self.window {
            TeamQuotaWindow::FiveHour => "five_hour",
            TeamQuotaWindow::Weekly => "weekly",
        }
    }

    /// When a mark made for it now ends.
    fn until(&self, now: Timestamp) -> Timestamp {
        let length = match self.window {
            TeamQuotaWindow::FiveHour => SignedDuration::from_hours(5),
            TeamQuotaWindow::Weekly => SignedDuration::from_hours(7 * 24),
        };
        self.resets_at.unwrap_or_else(|| now + length)
    }

    /// Whether `mark` was made for this same reset of the window.
    fn is_marked(&self, mark: Option<&str>, now: Timestamp) -> bool {
        mark.and_then(|mark| mark.parse::<Timestamp>().ok())
            .is_some_and(|until| {
                now < until
                    && self
                        .resets_at
                        .is_none_or(|reset| reset <= until + SAME_RESET)
            })
    }

    fn lifted_key(&self, sign_in: &SignIn) -> String {
        format!("quota-lifted:{}:{}", sign_in.key(), self.word())
    }

    fn warned_key(&self, sign_in: &SignIn, level: u8) -> String {
        format!("quota-warned:{}:{}:{level}", sign_in.key(), self.word())
    }
}

/// The fullest reading of each window.
fn fullest(readings: impl Iterator<Item = TeamQuotaReading>) -> Vec<Used> {
    let mut found: Vec<Used> = Vec::new();
    for reading in readings {
        let percent = if reading.is_limited {
            Some(100)
        } else {
            reading.used_percent
        };
        let Some(percent) = percent else {
            continue;
        };
        let used = Used {
            window: reading.window,
            percent,
            resets_at: reading.resets_at,
        };
        match found.iter_mut().find(|kept| kept.window == used.window) {
            Some(kept) if kept.percent >= used.percent => {}
            Some(kept) => *kept = used,
            None => found.push(used),
        }
    }
    found
}

/// The 5-hour and weekly windows of every model in `windows`, each at its fullest reading, and
/// when the newest of those was taken.
fn quota_of(windows: Vec<TeamQuotaReading>) -> InstanceQuota {
    let heard: Vec<TeamQuotaReading> = windows
        .into_iter()
        .filter(|reading| reading.name.is_none() && !reading.is_stale)
        .filter(|reading| reading.is_limited || reading.used_percent.is_some())
        .collect();
    let read_at = heard.iter().map(|reading| reading.observed_at).max();
    let used = fullest(heard.into_iter());
    let window = |window| {
        used.iter()
            .find(|used| used.window == window)
            .map(|used| QuotaWindow {
                percent: used.percent,
                resets_at: used.resets_at,
            })
    };
    InstanceQuota {
        five_hour: window(TeamQuotaWindow::FiveHour),
        weekly: window(TeamQuotaWindow::Weekly),
        read_at,
        codex: None,
    }
}

/// One goal that hears of a sign-in's quota.
pub(super) struct Hears {
    pub(super) goal: String,
    /// The cards and tasks of its that work with the sign-in.
    pub(super) members: Vec<String>,
    /// New work of its waits for it: its lead is woken.
    is_held_up: bool,
    /// Whose other accounts only the user sends its work to (`Project::left_to_user`).
    pub(super) left_to_user: Option<Provider>,
}

impl State {
    /// Every sign-in a card or an open task works with.
    fn crew_sign_ins(&self) -> HashSet<SignIn> {
        self.projects
            .iter()
            .flat_map(|project| &project.view.members)
            .map(|card| self.card_sign_in(card))
            .chain(self.tasks.values().map(|task| self.sign_in(task)))
            .collect()
    }

    pub(super) fn goals_using(&self, sign_in: &SignIn) -> Vec<Hears> {
        self.goals
            .values()
            .filter(|goal| !goal.is_archived)
            .filter_map(|goal| {
                let tasks: Vec<_> = self
                    .tasks
                    .values()
                    .filter(|task| task.goal == goal.id)
                    .collect();
                if tasks.is_empty() {
                    return None;
                }
                let project = self.project(&goal.project);
                let members: BTreeSet<String> = project
                    .into_iter()
                    .flat_map(|project| &project.view.members)
                    .filter(|card| self.card_sign_in(card) == *sign_in)
                    .map(|card| card.name.clone())
                    .chain(
                        tasks
                            .iter()
                            .filter(|task| self.sign_in(task) == *sign_in)
                            .map(|task| task.member_name.clone()),
                    )
                    .collect();
                let is_held_up = tasks.iter().any(|task| {
                    task.state == CrewTaskState::Waiting
                        && task.started_at.is_none()
                        && self.sign_in(task) == *sign_in
                });
                (!members.is_empty()).then(|| Hears {
                    goal: goal.id.clone(),
                    members: members.into_iter().collect(),
                    is_held_up,
                    left_to_user: project.and_then(|project| project.left_to_user(&sign_in.worker)),
                })
            })
            .collect()
    }
}

impl Crew {
    /// `account`'s usage as heard so far, counted as the holds here count it (`instance.quota`).
    /// Reading it starts nothing.
    pub(crate) fn account_quota(&self, account: InstanceId) -> InstanceQuota {
        quota_of(self.team.standing(account).windows)
    }

    /// Looks at every sign-in the crew works with: which are held, and whom to warn.
    pub(in crate::crew) async fn watch_quota(self: &Arc<Self>) {
        let looking = Arc::clone(&self.state().capacity.quota.looking);
        let _looking = looking.lock().await;
        self.keep_codex_read();
        let now = Timestamp::now();
        let sign_ins = self.state().crew_sign_ins();
        let mut held = HashMap::new();
        for sign_in in sign_ins {
            // At a limit it rests already, which is told.
            if self.limit_of(&self.state(), &sign_in, now).is_some() {
                continue;
            }
            let used = self.used_of(&sign_in, now);
            let mut resets = Vec::new();
            for used in used.iter().filter(|used| used.is_nearly_full()) {
                let lifted = self.quota_mark(used.lifted_key(&sign_in)).await;
                if !used.is_marked(lifted.as_deref(), now) {
                    resets.push(used.resets_at);
                }
            }
            // Of the sign-in as a whole: another window than the one warned of may hold it.
            let is_held = !resets.is_empty();
            for used in used {
                self.warn_once(&sign_in, used, is_held, now).await;
            }
            self.warn_of_running_out(&sign_in, now).await;
            if is_held {
                // Unknown while one of them is.
                let until = resets
                    .into_iter()
                    .collect::<Option<Vec<_>>>()
                    .and_then(|resets| resets.into_iter().max());
                held.insert(sign_in, until);
            }
        }
        self.hold_starts(held);
    }

    /// "Start anyway": what holds `sign_in` now does not until those windows reset.
    pub(super) async fn start_anyway(&self, sign_in: &SignIn) {
        let now = Timestamp::now();
        for used in self.used_of(sign_in, now) {
            if used.is_nearly_full() {
                let key = used.lifted_key(sign_in);
                self.keep_quota_mark(key, used.until(now)).await;
            }
        }
    }

    /// What `sign_in`'s current readings say of the windows every model counts against, and of
    /// those that limit an agent's own model.
    fn used_of(&self, sign_in: &SignIn, now: Timestamp) -> Vec<Used> {
        match &sign_in.worker {
            TeamMemberRef::Account(account) if sign_in.is_second => {
                let readings = self.state().second_windows.get(account).cloned();
                fullest(readings.unwrap_or_default().into_iter().filter(|reading| {
                    let is_current = reading
                        .resets_at
                        .map_or(reading.observed_at + UNDATED > now, |reset| reset > now);
                    reading.name.is_none() && !reading.is_stale && is_current
                }))
            }
            TeamMemberRef::Account(account) => fullest(
                self.team
                    .standing(*account)
                    .windows
                    .into_iter()
                    .filter(|reading| reading.name.is_none() && !reading.is_stale),
            ),
            TeamMemberRef::Codex(account) => {
                fullest(self.codex_stood(*account, now).windows.into_iter())
            }
            TeamMemberRef::Unknown => Vec::new(),
            TeamMemberRef::Agent(agent) => {
                let standing = self
                    .team
                    .agent_limits(agent, sign_in.family.as_deref(), now);
                // A named window counts only when it is what the agent is nearly full of.
                let named = standing.nearly_full;
                fullest(standing.windows.into_iter().filter(|reading| {
                    let limits = named == Some((reading.window, reading.resets_at));
                    !reading.is_stale && (reading.name.is_none() || limits)
                }))
            }
        }
    }

    /// What a lead that is `worker` with `choice` has used of each window, as its latest fresh
    /// readings say (`lead::live::planned`).
    pub(in crate::crew) fn lead_usage(
        &self,
        worker: &TeamMemberRef,
        choice: Option<cm_proto::ClaudeEngine>,
    ) -> Vec<LeadUsage> {
        let sign_in = self.state().sign_in_of(worker, choice);
        self.used_of(&sign_in, Timestamp::now())
            .into_iter()
            .map(|used| LeadUsage {
                window: used.window,
                percent: used.percent,
                resets_at: used.resets_at,
            })
            .collect()
    }

    /// When each window starts afresh, as far as known, that `worker` with `choice` has nearly
    /// used up, or the limit it is at is over: none of them while it has room for something new.
    pub(crate) fn nearly_full(
        &self,
        worker: &TeamMemberRef,
        choice: Option<cm_proto::ClaudeEngine>,
    ) -> Vec<Option<Timestamp>> {
        let now = Timestamp::now();
        let (sign_in, limited) = {
            let state = self.state();
            let sign_in = state.sign_in_of(worker, choice);
            let limited = self.limit_of(&state, &sign_in, now);
            (sign_in, limited)
        };
        let used = self.used_of(&sign_in, now).into_iter();
        let mut resets: Vec<_> = used
            .filter(Used::is_nearly_full)
            .map(|used| used.resets_at)
            .collect();
        if resets.is_empty() {
            resets.extend(limited);
        }
        resets
    }

    /// Warns of the highest level newly reached; the levels below count as told with it.
    async fn warn_once(&self, sign_in: &SignIn, used: Used, is_held: bool, now: Timestamp) {
        let mut due = Vec::new();
        for level in LEVELS.into_iter().filter(|level| used.percent >= *level) {
            let key = used.warned_key(sign_in, level);
            let mark = self.quota_mark(key.clone()).await;
            if !used.is_marked(mark.as_deref(), now) {
                due.push((level, key));
            }
        }
        let Some(&(level, _)) = due.first() else {
            return;
        };
        for (_, key) in due {
            self.keep_quota_mark(key, used.until(now)).await;
        }
        self.warn_of_quota(sign_in, used, level, is_held).await;
    }

    /// The person gets a desktop notice, and each 駕駛員 that works with the sign-in news.
    /// `is_held`: whether new starts on it wait now, which a week at 90 % does not.
    async fn warn_of_quota(&self, sign_in: &SignIn, used: Used, level: u8, is_held: bool) {
        let account = sign_in.worker.account();
        let (name, own, provider) = {
            let state = self.state();
            let Some(name) = state.worker_name(&sign_in.worker) else {
                return;
            };
            let own = account.and_then(|account| state.account_name(account));
            // The second sign-in's name says it already.
            let provider = state
                .provider_said(&sign_in.worker)
                .filter(|_| !sign_in.is_second);
            (sign_in.named(&name), own, provider)
        };
        let mut notice = Notice::new(NoticeCode::CrewQuotaNearlyFull, account);
        let mut param = |key: &str, value: String| notice.params.insert(key.into(), value);
        // An account goes by its own name there: whose agent it is comes beside it.
        param(
            "name",
            own.map_or_else(|| name.clone(), |own| sign_in.named(&own)),
        );
        if let Some(provider) = provider {
            param("provider", provider.as_str().to_owned());
        }
        param("window", used.word().into());
        param("percent", used.percent.to_string());
        param("level", level.to_string());
        param("holds", is_held.to_string());
        if let Some(resets_at) = used.resets_at {
            param("resetsAt", resets_at.to_string());
        }
        self.events.publish(Event::Notice(notice));
        let hears = self.state().goals_using(sign_in);
        for hears in hears {
            let news = News::Quota {
                worker: name.clone(),
                window: used.word().into(),
                percent: u32::from(used.percent),
                resets_at: used.resets_at,
                members: hears.members,
                is_held,
                left_to_user: hears.left_to_user,
            };
            self.tell(&hears.goal, news, is_held && hears.is_held_up)
                .await;
        }
    }

    /// Keeps what is held now; tasks of a sign-in whose hold changed are told anew.
    fn hold_starts(&self, held: HashMap<SignIn, Option<Timestamp>>) {
        let changed: HashSet<TeamMemberRef> = {
            let mut state = self.state();
            let before = std::mem::replace(&mut state.capacity.quota.held, held);
            let now = &state.capacity.quota.held;
            before
                .keys()
                .chain(now.keys())
                .filter(|sign_in| before.get(*sign_in) != now.get(*sign_in))
                .map(|sign_in| sign_in.worker.clone())
                .collect()
        };
        if changed.is_empty() {
            return;
        }
        for worker in &changed {
            self.publish_tasks_of_worker(worker);
        }
        self.tell_workers();
        self.kick();
    }

    pub(super) async fn quota_mark(&self, key: String) -> Option<String> {
        self.store
            .call(move |store| store.crew_mark(&key))
            .await
            .ok()
            .flatten()
    }

    pub(super) async fn keep_quota_mark(&self, key: String, until: Timestamp) {
        let value = until.to_string();
        let kept = self
            .store
            .call(move |store| store.set_crew_mark(&key, &value))
            .await;
        if let Err(error) = kept {
            tracing::warn!(code = %error.code, "could not keep what was said of a quota");
        }
    }
}

#[cfg(test)]
mod tests {
    use cm_proto::TeamQuotaSource;

    use super::*;
    use crate::team::quota::book::{QuotaBook, Reading};

    fn reading(window: TeamQuotaWindow, percent: u8, resets_at: Option<&str>) -> TeamQuotaReading {
        TeamQuotaReading {
            window,
            minutes: None,
            name: None,
            source: Some(TeamQuotaSource::ClaudeCode),
            used_percent: Some(percent),
            resets_at: resets_at.map(|at| at.parse().unwrap()),
            is_limited: false,
            is_stale: false,
            observed_at: "2026-12-05T00:00:00Z".parse().unwrap(),
            runs_out_at: None,
        }
    }

    #[test]
    fn the_fullest_reading_of_each_window_counts_and_marks_end_with_the_reset() {
        use TeamQuotaWindow::{FiveHour, Weekly};
        let reset = Some("2026-12-05T05:00:00Z");
        let mut limited = reading(Weekly, 10, reset);
        limited.is_limited = true;
        let used = fullest(
            [
                reading(FiveHour, 40, reset),
                reading(Weekly, 96, reset),
                reading(FiveHour, 91, reset),
                limited,
            ]
            .into_iter(),
        );
        let percents: Vec<_> = used
            .iter()
            .map(|used| (used.window, used.percent))
            .collect();
        assert_eq!(percents, [(FiveHour, 91), (Weekly, 100)]);

        let now: Timestamp = "2026-12-05T01:00:00Z".parse().unwrap();
        let five_hour = used[0];
        assert!(five_hour.is_nearly_full());
        let mark = five_hour.until(now).to_string();
        assert!(five_hour.is_marked(Some(&mark), now));
        // A minute's difference is the same reset; the next window's is not.
        let near = Used {
            resets_at: Some("2026-12-05T05:01:00Z".parse().unwrap()),
            ..five_hour
        };
        assert!(near.is_marked(Some(&mark), now));
        let next = Used {
            resets_at: Some("2026-12-05T10:00:00Z".parse().unwrap()),
            ..five_hour
        };
        assert!(!next.is_marked(Some(&mark), now));
        // Without a reset a mark lasts as long as the window.
        let unknown = Used {
            resets_at: None,
            ..five_hour
        };
        assert_eq!(unknown.until(now).to_string(), "2026-12-05T06:00:00Z");
        let after = "2026-12-05T06:00:00Z".parse().unwrap();
        assert!(!unknown.is_marked(Some("2026-12-05T06:00:00Z"), after));
        assert!(!five_hour.is_marked(None, now) && !five_hour.is_marked(Some("x"), now));
    }

    /// A book of `account`'s readings: kind, share used, when it resets, when it was read.
    fn book_of(account: InstanceId, readings: &[(&str, u8, &str, &str)]) -> QuotaBook {
        let mut book = QuotaBook::default();
        for (kind, percent, resets_at, observed_at) in readings {
            let reading = Reading {
                used_percent: Some(*percent),
                resets_at: Some(resets_at.parse().unwrap()),
                is_limited: *percent >= 100,
                observed_at: observed_at.parse().unwrap(),
            };
            book.observe(account, kind, reading);
        }
        book
    }

    #[test]
    fn instance_quota_is_each_window_of_every_model_at_its_fullest() {
        let account = InstanceId::generate();
        let (soon, week) = ("2026-12-05T05:00:00Z", "2026-12-09T00:00:00Z");
        let book = book_of(
            account,
            &[
                ("five_hour", 42, soon, "2026-12-05T00:10:00Z"),
                ("seven_day", 100, week, "2026-12-05T00:20:00Z"),
                ("seven_day_opus", 70, week, "2026-12-05T00:30:00Z"),
            ],
        );
        let now = "2026-12-05T01:00:00Z".parse().unwrap();
        let quota = quota_of(book.standing(account, now).windows);
        let window = |percent, at: &str| {
            Some(QuotaWindow {
                percent,
                resets_at: Some(at.parse().unwrap()),
            })
        };
        assert_eq!(quota.five_hour, window(42, soon));
        assert_eq!(quota.weekly, window(100, week));
        assert_eq!(quota.read_at, Some("2026-12-05T00:20:00Z".parse().unwrap()));
    }

    #[test]
    fn instance_quota_is_null_for_what_was_not_read_since_it_reset() {
        let account = InstanceId::generate();
        let now = "2026-12-05T01:00:00Z".parse().unwrap();
        let null = serde_json::json!({"fiveHour": null, "weekly": null, "readAt": null});
        let never_read = quota_of(QuotaBook::default().standing(account, now).windows);
        assert_eq!(serde_json::to_value(never_read).unwrap(), null);

        let reset = book_of(
            account,
            &[(
                "five_hour",
                80,
                "2026-12-05T00:30:00Z",
                "2026-12-04T20:00:00Z",
            )],
        );
        let quota = quota_of(reset.standing(account, now).windows);
        assert_eq!(serde_json::to_value(quota).unwrap(), null);
    }
}
