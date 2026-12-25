//! Why a 駕駛員 cannot go on: a turn that ended on a usage limit or a sign-in, as Claude Code
//! worded it (with the tasks' reading of its reset time, `team/cause.rs`) or as Codex told it, and
//! the leads passed over for a while because of it. 駕駛員 changes hands on any limit at once.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard};

use cm_model::{InstanceId, Provider};
use cm_proto::{CodexQuota, CrewProblem, TeamHandoverCause, TeamMemberRef, TeamQuotaWindow};
use jiff::{SignedDuration, Timestamp};

use super::lock;
use crate::crew::engine::{self, End, Failure, account_codex};
use crate::crew::lead_port::LeadUsage;

/// The share of a usage window past which a goal moves to another lead card ahead.
const PLANNED_AT: u8 = 90;
/// How long an account that reached a limit, but no weekly one, is passed over when nothing says
/// when it resets; it is tried again then, and passed over again if it is still limited.
const LIMIT_AWAY: SignedDuration = SignedDuration::from_hours(1);
const WEEKLY_AWAY: SignedDuration = SignedDuration::from_hours(6);
/// An account whose sign-in ended, or whose conversation could not start.
const SIGNED_OUT_AWAY: SignedDuration = SignedDuration::from_mins(10);
const UNAVAILABLE_AWAY: SignedDuration = SignedDuration::from_mins(2);
/// One whose Claude Code refuses the conversation until the person changes something.
const REFUSED_AWAY: SignedDuration = SignedDuration::from_mins(15);

/// What ended a turn, as far as a change of leads goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Trouble {
    Limit(TeamHandoverCause),
    SignedOut,
}

impl Trouble {
    pub(super) fn cause(self) -> TeamHandoverCause {
        match self {
            Self::Limit(cause) => cause,
            Self::SignedOut => TeamHandoverCause::SignInEnded,
        }
    }

    /// How long its account is passed over when nothing says better.
    fn away(self) -> SignedDuration {
        match self {
            Self::Limit(TeamHandoverCause::WeeklyLimit) => WEEKLY_AWAY,
            Self::Limit(_) => LIMIT_AWAY,
            Self::SignedOut => SIGNED_OUT_AWAY,
        }
    }
}

/// The fullest window `usage` has nearly used up, if any.
pub(super) fn nearly_full(usage: &[LeadUsage]) -> Option<LeadUsage> {
    usage
        .iter()
        .filter(|used| used.percent >= PLANNED_AT)
        .max_by_key(|used| used.percent)
        .copied()
}

/// Whether a lead that left a goal for `cause` was at a usage limit.
pub(super) fn is_limit(cause: TeamHandoverCause) -> bool {
    matches!(
        cause,
        TeamHandoverCause::FiveHourLimit
            | TeamHandoverCause::WeeklyLimit
            | TeamHandoverCause::UsageLimit
    )
}

/// Which limit a lead that has used up `usage` is at: the window's that resets last.
pub(super) fn cause_of(usage: &[LeadUsage]) -> TeamHandoverCause {
    let full = usage.iter().filter(|used| used.percent >= 100);
    match full
        .max_by_key(|used| used.resets_at)
        .map(|used| used.window)
    {
        Some(TeamQuotaWindow::FiveHour) => TeamHandoverCause::FiveHourLimit,
        Some(TeamQuotaWindow::Weekly) => TeamHandoverCause::WeeklyLimit,
        None => TeamHandoverCause::UsageLimit,
    }
}

const WEEKLY: &[&str] = &["weekly", "7-day", "7 day", "seven-day"];

/// A limit of neither window: usage credits (extra usage before) used up or at the cap set for a
/// month, an API balance, a quota.
const OF_NO_WINDOW: &[&str] = &[
    "out of usage credits",
    "out of extra usage",
    "monthly",
    "credit balance",
    "quota",
];

/// What Claude Code's words for a failed turn (`turn_error`'s detail) say, if anything a change
/// of leads cares about: a limit is known as a member's is (`engine::ends`), so one of the
/// service itself, which passes within minutes, is none.
pub(super) fn trouble(detail: &str) -> Option<Trouble> {
    let lowered = detail.to_lowercase();
    if crate::team::says_signed_out(&lowered) {
        return Some(Trouble::SignedOut);
    }
    if !engine::is_limit(detail) {
        return None;
    }
    let has = |words: &[&str]| words.iter().any(|word| lowered.contains(word));
    Some(Trouble::Limit(match crate::team::limit_window(&lowered) {
        Some(TeamQuotaWindow::Weekly) => TeamHandoverCause::WeeklyLimit,
        Some(TeamQuotaWindow::FiveHour) => TeamHandoverCause::FiveHourLimit,
        None if has(WEEKLY) => TeamHandoverCause::WeeklyLimit,
        None if has(OF_NO_WINDOW) => TeamHandoverCause::UsageLimit,
        None => TeamHandoverCause::FiveHourLimit,
    }))
}

/// What the notice of a turn that failed with Codex says, if anything a change of leads cares
/// about, as a member's is read; until when, where it or the account's `quota` knows.
pub(super) fn of_codex(
    failure: &Failure,
    quota: Option<&CodexQuota>,
) -> Option<(Trouble, Option<Timestamp>)> {
    match account_codex::of_turn(failure, quota) {
        End::Limit { until, .. } => {
            let cause = match failure.limit.and_then(|limit| limit.window) {
                Some(TeamQuotaWindow::FiveHour) => TeamHandoverCause::FiveHourLimit,
                Some(TeamQuotaWindow::Weekly) => TeamHandoverCause::WeeklyLimit,
                None => TeamHandoverCause::UsageLimit,
            };
            Some((Trouble::Limit(cause), until))
        }
        End::Unavailable {
            problem: CrewProblem::SignedOut,
            ..
        } => Some((Trouble::SignedOut, None)),
        _ => None,
    }
}

/// When a limit Claude Code's words name resets, read as the tasks' limits are
/// (`team/cause.rs`): only when the words say; this computer's time zone unless they name one.
pub(super) fn reset_of(detail: &str, now: Timestamp) -> Option<Timestamp> {
    let reset = crate::team::limit_reset(detail)?;
    let until = crate::team::limit_until(Some(&reset), now, &jiff::tz::TimeZone::system());
    (until > now).then_some(until)
}

/// An account passed over until `until`, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Away {
    pub(super) until: Timestamp,
    pub(super) cause: TeamHandoverCause,
    /// In plain words, when the cause alone does not say.
    pub(super) detail: Option<String>,
}

/// A lead's sign-in: an account's, whose agent it is for, and whether it is a second one there.
pub(super) type Key = (InstanceId, Provider, bool);

#[derive(Default)]
pub(super) struct Book(Mutex<HashMap<Key, Away>>);

impl Book {
    fn lock(&self) -> MutexGuard<'_, HashMap<Key, Away>> {
        lock(&self.0)
    }

    /// `account` ran into `trouble` at `now`; `until` is when it is known to be over.
    pub(super) fn ran_into(
        &self,
        key: Key,
        trouble: Trouble,
        until: Option<Timestamp>,
        now: Timestamp,
    ) {
        let until = until
            .filter(|until| *until > now)
            .unwrap_or_else(|| now.saturating_add(trouble.away()).unwrap_or(now));
        self.keep_away(key, until, trouble.cause(), None);
    }

    /// `account` could not take a goal at `now`, as `detail` says.
    pub(super) fn unavailable(&self, key: Key, detail: Option<String>, now: Timestamp) {
        let until = now.saturating_add(UNAVAILABLE_AWAY).unwrap_or(now);
        self.keep_away(key, until, TeamHandoverCause::Unavailable, detail);
    }

    /// `account`'s Claude Code refused a goal's conversation at `now`, in these words.
    pub(super) fn refused(&self, key: Key, words: String, now: Timestamp) {
        let until = now.saturating_add(REFUSED_AWAY).unwrap_or(now);
        self.keep_away(key, until, TeamHandoverCause::Unavailable, Some(words));
    }

    /// The person is there, and may have changed what kept `worker` from taking a goal, with
    /// whichever sign-in.
    pub(super) fn forget_unavailable(&self, worker: &TeamMemberRef) {
        self.lock().retain(|(account, provider, _), away| {
            away.cause != TeamHandoverCause::Unavailable
                || *worker != TeamMemberRef::of(*account, *provider)
        });
    }

    fn keep_away(
        &self,
        key: Key,
        until: Timestamp,
        cause: TeamHandoverCause,
        detail: Option<String>,
    ) {
        let away = Away {
            until,
            cause,
            detail,
        };
        self.lock().insert(key, away);
    }

    /// Why `account` is passed over at `now`, if it is.
    pub(super) fn away(&self, key: Key, now: Timestamp) -> Option<Away> {
        let mut book = self.lock();
        book.retain(|_, away| away.until > now);
        book.get(&key).cloned()
    }

    /// Its limit is over: it is no longer passed over for that.
    pub(super) fn forget_limit(&self, key: Key) {
        let mut book = self.lock();
        if book.get(&key).is_some_and(|away| is_limit(away.cause)) {
            book.remove(&key);
        }
    }

    /// Its sign-in came back: it is no longer passed over for that.
    pub(super) fn forget_signed_out(&self, key: Key) {
        let mut book = self.lock();
        if book
            .get(&key)
            .is_some_and(|away| away.cause == TeamHandoverCause::SignInEnded)
        {
            book.remove(&key);
        }
    }
}

#[cfg(test)]
mod tests {
    use cm_proto::chat::notice;
    use cm_proto::{CodexQuotaWindow, CodexWindowKind};

    use super::*;

    #[test]
    fn reads_claude_codes_words_for_a_limit_or_a_sign_in() {
        assert_eq!(
            trouble("You've hit your limit · resets 3pm (Asia/Taipei)"),
            Some(Trouble::Limit(TeamHandoverCause::FiveHourLimit))
        );
        assert_eq!(
            trouble("You\u{2019}ve hit your weekly limit · resets Dec 1"),
            Some(Trouble::Limit(TeamHandoverCause::WeeklyLimit))
        );
        assert_eq!(
            trouble("Claude usage limit reached. Your limit will reset at 5pm"),
            Some(Trouble::Limit(TeamHandoverCause::FiveHourLimit))
        );
        assert_eq!(
            trouble("Invalid API key · Please run /login"),
            Some(Trouble::SignedOut)
        );
        // None of these is a window's, unless they name one.
        for used_up in [
            "Credit balance is too low",
            "You're out of extra usage · resets 3pm (Asia/Taipei)",
            "You're out of usage credits. Run /usage-credits to keep using Opus",
            "Your organization is out of usage credits. Contact your admin to add more.",
            "The organization you're using is out of usage credits for Claude Code",
            "You've hit your monthly spend limit · /usage-credits to raise it",
            "You've hit your org's monthly usage limit",
            "Quota exceeded for this model",
        ] {
            assert_eq!(
                trouble(used_up),
                Some(Trouble::Limit(TeamHandoverCause::UsageLimit)),
                "{used_up}"
            );
        }
        for (names_one, window) in [
            (
                "You've hit your session limit · out of usage credits",
                TeamHandoverCause::FiveHourLimit,
            ),
            (
                "You've hit your weekly limit · out of usage credits",
                TeamHandoverCause::WeeklyLimit,
            ),
        ] {
            assert_eq!(
                trouble(names_one),
                Some(Trouble::Limit(window)),
                "{names_one}"
            );
        }
        for passes in [
            "API Error: 429 Rate limit exceeded",
            "API Error: 500 overloaded",
            // It names the plan's limit to say that it is not that.
            "API Error: Server is temporarily limiting requests (not your usage limit) · Number \
             of request tokens has exceeded your per-minute rate limit",
        ] {
            assert_eq!(trouble(passes), None, "{passes}");
        }
    }

    #[test]
    fn reads_the_reset_time_when_the_words_give_one() {
        let now = Timestamp::from_second(1_764_000_000).unwrap();
        let until = reset_of("You've hit your limit · resets in 2 hours", now).unwrap();
        assert_eq!(until.duration_since(now).as_secs(), 2 * 60 * 60);
        assert_eq!(
            reset_of("You've hit your limit", now),
            None,
            "the fallback is the book's"
        );
    }

    #[test]
    fn passes_an_account_over_until_its_time() {
        let book = Book::default();
        let member = (InstanceId::generate(), Provider::Claude, false);
        let now = Timestamp::UNIX_EPOCH;
        book.ran_into(
            member,
            Trouble::Limit(TeamHandoverCause::FiveHourLimit),
            None,
            now,
        );
        let away = book.away(member, now).unwrap();
        assert_eq!(away.until, now.saturating_add(LIMIT_AWAY).unwrap());
        assert!(book.away(member, away.until).is_none(), "over by then");
        let later = now.saturating_add(SignedDuration::from_hours(3)).unwrap();
        book.ran_into(member, Trouble::SignedOut, Some(later), now);
        assert_eq!(
            book.away(member, now).unwrap().until,
            later,
            "a known time wins"
        );
        book.forget_signed_out(member);
        assert!(book.away(member, now).is_none());
        book.unavailable(member, Some("Linux did not start".into()), now);
        let away = book.away(member, now).unwrap();
        assert_eq!(away.cause, TeamHandoverCause::Unavailable);
        assert_eq!(away.detail.as_deref(), Some("Linux did not start"));
    }

    #[test]
    fn every_limit_is_over_once_the_rest_is_ended() {
        let book = Book::default();
        let member = (InstanceId::generate(), Provider::Claude, false);
        let now = Timestamp::UNIX_EPOCH;
        for cause in [
            TeamHandoverCause::FiveHourLimit,
            TeamHandoverCause::WeeklyLimit,
            TeamHandoverCause::UsageLimit,
        ] {
            book.ran_into(member, Trouble::Limit(cause), None, now);
            assert_eq!(book.away(member, now).unwrap().cause, cause);
            book.forget_limit(member);
            assert_eq!(book.away(member, now), None, "{cause:?}");
        }
        book.ran_into(member, Trouble::SignedOut, None, now);
        book.forget_limit(member);
        assert!(book.away(member, now).is_some(), "signed out all the same");
    }

    fn failed(params: &[(&str, &str)]) -> Failure {
        let params = params.iter().copied();
        let params = params.map(|(key, value)| (key.to_owned(), value.to_owned()));
        Failure::of(&params.collect())
    }

    #[test]
    fn reads_what_the_notice_of_a_turn_with_codex_says_beside_its_words() {
        let at = "2026-11-02T08:00:00Z";
        let limit = |window: Option<&str>, resets_at: Option<&str>| {
            let mut params = vec![
                (notice::DETAIL, "You\u{2019}ve hit your usage limit."),
                (notice::KIND, notice::USAGE_LIMIT),
            ];
            params.extend(window.map(|window| (notice::WINDOW, window)));
            params.extend(resets_at.map(|at| (notice::RESETS_AT, at)));
            of_codex(&failed(&params), None)
        };
        let known = Some(at.parse().unwrap());
        for (window, resets_at, cause, until) in [
            (
                Some("five_hour"),
                Some(at),
                TeamHandoverCause::FiveHourLimit,
                known,
            ),
            (
                Some("seven_day"),
                None,
                TeamHandoverCause::WeeklyLimit,
                None,
            ),
            // A window of another length is neither.
            (
                Some("30_days"),
                Some(at),
                TeamHandoverCause::UsageLimit,
                known,
            ),
            (None, None, TeamHandoverCause::UsageLimit, None),
        ] {
            let read = limit(window, resets_at);
            assert_eq!(read, Some((Trouble::Limit(cause), until)), "{window:?}");
        }
        let said = |words: &str| of_codex(&failed(&[(notice::DETAIL, words)]), None);
        let spent = said("You\u{2019}ve reached your spend limit. Increase it to go on.");
        let usage = Trouble::Limit(TeamHandoverCause::UsageLimit);
        assert_eq!(spent, Some((usage, None)));
        for signed_out in [
            "API Error: 401 · unexpected status 401 Unauthorized",
            "Your session has ended. Please sign in again.",
        ] {
            assert_eq!(
                said(signed_out),
                Some((Trouble::SignedOut, None)),
                "{signed_out}"
            );
        }
        for passes in [
            "API Error: 503 · Selected model is at capacity.",
            "This request was blocked due to a misalignment policy violation.",
            "",
        ] {
            assert_eq!(said(passes), None, "{passes}");
        }
    }

    #[test]
    fn the_quota_of_the_account_tells_how_long_when_the_notice_does_not() {
        let now = Timestamp::now();
        let later = |hours| {
            now.saturating_add(SignedDuration::from_hours(hours))
                .unwrap()
        };
        let window = |minutes, percent, resets_at| CodexQuotaWindow {
            kind: CodexWindowKind::of(Some(minutes)),
            percent,
            resets_at: Some(resets_at),
            minutes: Some(minutes),
        };
        let quota = CodexQuota {
            windows: vec![window(300, 100, later(2)), window(10_080, 40, later(90))],
            is_reached: true,
            is_workspace_limit: false,
            plan: None,
            read_at: Some(now),
        };
        let failure = failed(&[
            (notice::DETAIL, "You\u{2019}ve hit your usage limit."),
            (notice::KIND, notice::USAGE_LIMIT),
        ]);
        let (_, until) = of_codex(&failure, Some(&quota)).unwrap();
        assert_eq!(until, Some(later(2)));
    }

    #[test]
    fn an_accounts_two_and_its_two_sign_ins_are_passed_over_apart() {
        let book = Book::default();
        let (account, now) = (InstanceId::generate(), Timestamp::UNIX_EPOCH);
        let claude = (account, Provider::Claude, false);
        let second = (account, Provider::Claude, true);
        let codex = (account, Provider::Codex, false);
        for key in [claude, second, codex] {
            book.unavailable(key, None, now);
        }
        book.forget_unavailable(&TeamMemberRef::Codex(account));
        assert!(book.away(codex, now).is_none());
        assert!(book.away(claude, now).is_some() && book.away(second, now).is_some());
        book.ran_into(claude, Trouble::SignedOut, None, now);
        book.forget_unavailable(&TeamMemberRef::Account(account));
        assert!(book.away(second, now).is_none(), "with either sign-in");
        let left = book.away(claude, now).unwrap();
        assert_eq!(
            left.cause,
            TeamHandoverCause::SignInEnded,
            "no try of theirs mends it"
        );
    }
}
