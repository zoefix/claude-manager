//! The pace of 駕駛員's news (`docs/crew.md`〈規則〉 7), so that news does not cut a long piece of
//! work into pieces. Each tier but `Now` goes in at most once a gap, `min(2, N)` minutes for
//! questions and N for the rest, N being the project's `newsMinutes`: the first after a quiet gap
//! at once, what comes within a gap together once it is over. In the middle of a turn a tier goes
//! in only once its oldest waited a whole gap too. Between turns, what wakes the lead takes all
//! the rest along. At 0 nothing is held back, as before there were tiers.

use std::time::Duration;

use tokio::time::Instant;

use super::Waiting;
use super::kinds::Tier;

/// The longest gap of questions, so that the lead has most of its ten minutes for a command
/// before the person decides it too (`asks/lead_first.rs`).
const MOST_ASKS_MINUTES: u32 = 2;

/// A project's `newsMinutes`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Pace(pub(super) u32);

impl Pace {
    pub(super) fn is_tiered(self) -> bool {
        self.0 > 0
    }

    /// How far apart a tier's messages go in; none for one never held back.
    fn gap(self, tier: Tier) -> Option<Duration> {
        let minutes = match tier {
            Tier::Now => 0,
            Tier::Asks => self.0.min(MOST_ASKS_MINUTES),
            Tier::Reports => self.0,
        };
        (minutes > 0).then(|| Duration::from_secs(u64::from(minutes) * 60))
    }
}

/// When a goal's news of each held tier last went in.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Last {
    asks: Option<Instant>,
    reports: Option<Instant>,
}

impl Last {
    fn of(self, tier: Tier) -> Option<Instant> {
        match tier {
            Tier::Now => None,
            Tier::Asks => self.asks,
            Tier::Reports => self.reports,
        }
    }

    pub(super) fn went_in(&mut self, tier: Tier, at: Instant) {
        match tier {
            Tier::Now => {}
            Tier::Asks => self.asks = Some(at),
            Tier::Reports => self.reports = Some(at),
        }
    }
}

/// All of `waiting`, in the order they are told: by tier, then oldest first.
pub(super) fn all(waiting: &[Waiting], pace: Pace) -> Vec<usize> {
    let mut all: Vec<usize> = (0..waiting.len()).collect();
    if pace.is_tiered() {
        all.sort_by_key(|&at| waiting[at].news.tier());
    }
    all
}

/// Which of `waiting` go in now, in the order they are told: in the middle of a turn
/// (`is_turn_on`) or between turns.
pub(super) fn chosen(
    waiting: &[Waiting],
    pace: Pace,
    last: Last,
    now: Instant,
    is_turn_on: bool,
) -> Vec<usize> {
    if !pace.is_tiered() {
        let all = 0..waiting.len();
        return all
            .filter(|&at| !is_turn_on || waiting[at].news.is_urgent_untiered())
            .collect();
    }
    let due = [Tier::Now, Tier::Asks, Tier::Reports]
        .map(|tier| is_due(waiting, pace, last, now, is_turn_on, tier));
    let chosen: Vec<usize> = all(waiting, pace)
        .into_iter()
        .filter(|&at| due[waiting[at].news.tier() as usize])
        .collect();
    if !is_turn_on && chosen.iter().any(|&at| waiting[at].wakes) {
        return all(waiting, pace);
    }
    chosen
}

fn is_due(
    waiting: &[Waiting],
    pace: Pace,
    last: Last,
    now: Instant,
    is_turn_on: bool,
    tier: Tier,
) -> bool {
    let Some(gap) = pace.gap(tier) else {
        return true;
    };
    let is_rested = last
        .of(tier)
        .is_none_or(|last| now.saturating_duration_since(last) >= gap);
    if !is_turn_on {
        return is_rested;
    }
    let oldest = waiting
        .iter()
        .filter(|one| one.news.tier() == tier)
        .map(|one| one.since)
        .min();
    is_rested && oldest.is_some_and(|oldest| now.saturating_duration_since(oldest) >= gap)
}

/// Whether news that wakes the lead may go in now, between turns.
pub(super) fn wakes_now(waiting: &[Waiting], pace: Pace, last: Last, now: Instant) -> bool {
    chosen(waiting, pace, last, now, false)
        .into_iter()
        .any(|at| waiting[at].wakes)
}

/// The soonest time still to come at which news that wakes the lead, held back now, may go in,
/// in the middle of a turn or between turns.
pub(super) fn next(waiting: &[Waiting], pace: Pace, last: Last, now: Instant) -> Option<Instant> {
    [Tier::Asks, Tier::Reports]
        .into_iter()
        .filter_map(|tier| {
            let gap = pace.gap(tier)?;
            let held = || waiting.iter().filter(move |one| one.news.tier() == tier);
            if !held().any(|one| one.wakes) {
                return None;
            }
            let rested = last.of(tier).map(|last| last + gap);
            let waited = held().map(|one| one.since).min()? + gap;
            let in_turn = rested.map_or(waited, |rested| rested.max(waited));
            [rested, Some(in_turn)]
                .into_iter()
                .flatten()
                .filter(|at| *at > now)
                .min()
        })
        .min()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crew::news::News;

    const MINUTE: Duration = Duration::from_secs(60);

    fn stopped() -> News {
        News::Stopped {
            task: "t00001".into(),
            title: "Login".into(),
            member: "Front".into(),
            reason: "error".into(),
            detail: None,
        }
    }

    fn asked() -> News {
        News::Question {
            task: "t00002".into(),
            title: "Deploy".into(),
            member: "Back".into(),
            question: "To publish.".into(),
            options: Vec::new(),
            command: Some("git push".into()),
            asked: Some("q1".into()),
            summary: None,
            held: None,
            script: None,
        }
    }

    fn watched() -> News {
        News::Watch {
            watch: "w1".into(),
            what: "file done".into(),
            met: true,
            is_cancelled: false,
            detail: None,
            note: None,
            times: None,
            sent: None,
        }
    }

    fn paused() -> News {
        News::Paused { paused: true }
    }

    fn waiting(news: News, wakes: bool, since: Instant) -> Waiting {
        Waiting {
            id: 0,
            news,
            wakes,
            since,
        }
    }

    /// 09JFB2J1, SRPTGR5E.
    #[tokio::test(start_paused = true)]
    async fn in_a_turn_what_can_wait_goes_in_only_once_it_waited_a_whole_gap() {
        let start = Instant::now();
        let all = [
            waiting(watched(), true, start),
            waiting(asked(), true, start),
            waiting(stopped(), true, start),
        ];
        let pace = Pace(5);
        let last = Last::default();
        assert_eq!(
            chosen(&all, pace, last, start, true),
            [2],
            "what cannot wait"
        );
        let later = start + 2 * MINUTE;
        assert_eq!(chosen(&all, pace, last, later, true), [2, 1], "questions");
        assert_eq!(
            chosen(&all, pace, last, start + 5 * MINUTE, true),
            [2, 1, 0],
            "all, by tier"
        );
        assert_eq!(next(&all, pace, last, start), Some(later));
    }

    /// 09JFB2J1, SRPTGR5E.
    #[tokio::test(start_paused = true)]
    async fn between_turns_the_first_after_a_quiet_gap_wakes_the_lead_and_takes_the_rest() {
        let start = Instant::now();
        let all = [
            waiting(watched(), true, start),
            waiting(asked(), true, start),
        ];
        let pace = Pace(5);
        let mut last = Last::default();
        assert_eq!(chosen(&all, pace, last, start, false), [1, 0]);
        last.went_in(Tier::Asks, start);
        last.went_in(Tier::Reports, start);
        let soon = start + MINUTE;
        assert!(chosen(&all, pace, last, soon, false).is_empty());
        assert!(!wakes_now(&all, pace, last, soon));
        assert_eq!(next(&all, pace, last, soon), Some(start + 2 * MINUTE));
        assert_eq!(
            chosen(&all, pace, last, start + 2 * MINUTE, false),
            [1, 0],
            "the question wakes it; the report goes along"
        );
        let reports = [waiting(watched(), true, start)];
        assert_eq!(next(&reports, pace, last, soon), Some(start + 5 * MINUTE));
    }

    #[tokio::test(start_paused = true)]
    async fn what_wakes_nobody_goes_along_and_is_never_woken_for() {
        let start = Instant::now();
        let all = [
            waiting(paused(), false, start),
            waiting(watched(), false, start),
        ];
        let pace = Pace(5);
        let mut last = Last::default();
        last.went_in(Tier::Reports, start);
        assert_eq!(chosen(&all, pace, last, start, false), [0]);
        assert!(!wakes_now(&all, pace, last, start));
        assert_eq!(next(&all, pace, last, start), None);
    }

    /// 09JFB2J1, SRPTGR5E.
    #[tokio::test(start_paused = true)]
    async fn at_zero_news_comes_as_it_did_before_the_tiers() {
        let start = Instant::now();
        let all = [
            waiting(watched(), true, start),
            waiting(
                News::Lineup {
                    applied: false,
                    cards: Vec::new(),
                },
                true,
                start,
            ),
            waiting(
                News::ChatsBusy {
                    tasks: vec!["t00003".into()],
                },
                true,
                start,
            ),
        ];
        let mut last = Last::default();
        last.went_in(Tier::Reports, start);
        let pace = Pace(0);
        assert_eq!(chosen(&all, pace, last, start, true), [0, 1]);
        assert_eq!(chosen(&all, pace, last, start, false), [0, 1, 2]);
        assert!(wakes_now(&all, pace, last, start));
        assert_eq!(next(&all, pace, last, start), None);
    }

    #[test]
    fn questions_are_held_back_two_minutes_at_most() {
        assert_eq!(Pace(1).gap(Tier::Asks), Some(MINUTE));
        assert_eq!(Pace(30).gap(Tier::Asks), Some(2 * MINUTE));
        assert_eq!(Pace(30).gap(Tier::Reports), Some(30 * MINUTE));
        assert_eq!(Pace(30).gap(Tier::Now), None);
        assert_eq!(Pace(0).gap(Tier::Reports), None);
    }
}
