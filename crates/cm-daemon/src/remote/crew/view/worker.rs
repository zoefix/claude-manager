use cm_proto::{CrewWorkerSignIn, HostUsage, TeamMemberRef, TeamQuotaReading};
use cm_remote::api as phone;
use cm_remote::api::limits::CREW_LINE_BYTES;

use super::text::Places;
use super::{View, name_of, words};

/// Usage windows of one sign-in a phone is shown.
const MAX_WINDOWS: usize = 12;
/// Tasks or goals of one worker.
const MAX_LISTED: usize = 256;
/// Model families of one agent at their limit, and the longest name of one.
const MAX_FAMILIES: usize = 8;
const MAX_FAMILY_CHARS: usize = 100;

impl View {
    /// Whether this phone's lists have `worker`: it names an account's Codex only once it was
    /// given `codex`, and could tell two of them apart by nothing.
    pub(super) fn lists(&self, worker: &TeamMemberRef) -> bool {
        match worker {
            TeamMemberRef::Codex(_) => self.codex,
            TeamMemberRef::Account(_) | TeamMemberRef::Agent(_) | TeamMemberRef::Unknown => true,
        }
    }

    pub(crate) fn workers(&self, found: &[cm_proto::CrewWorker]) -> Vec<phone::CrewWorker> {
        found
            .iter()
            .filter(|one| self.lists(&one.worker))
            .map(|one| self.worker(one))
            .collect()
    }

    /// The usage windows of `worker`: which of an account's two they are of, it says alone.
    pub(super) fn usage_windows(
        &self,
        worker: &TeamMemberRef,
        readings: &[TeamQuotaReading],
    ) -> Vec<phone::CrewQuota> {
        let is_codex = self.codex && matches!(worker, TeamMemberRef::Codex(_));
        let codex = is_codex.then_some(phone::CrewQuotaSource::AccountCodex);
        let shown = readings.iter().take(MAX_WINDOWS).map(quota);
        shown
            .map(|shown| phone::CrewQuota {
                source: codex.or(shown.source),
                ..shown
            })
            .collect()
    }

    pub(crate) fn worker(&self, found: &cm_proto::CrewWorker) -> phone::CrewWorker {
        let cm_proto::CrewWorker {
            worker: who,
            name,
            kind,
            state,
            until,
            problem,
            detail,
            windows,
            running,
            leading,
            is_live,
            desktop,
            holds_new_starts,
            family_rests,
        } = found;
        let places = self.places();
        self.shown(phone::CrewWorker {
            worker: self.worker_ref(who),
            name: name_of(name),
            kind: match who {
                TeamMemberRef::Codex(_) if self.codex => phone::CrewWorkerKind::AccountCodex,
                _ => words::worker_kind(*kind),
            },
            standing: phone::CrewStanding {
                state: words::worker_state(*state),
                until: *until,
                problem: problem.map(words::problem_as_is),
                detail: plain(&places, detail.as_deref()),
                windows: self.usage_windows(who, windows),
                holds_new_starts: *holds_new_starts,
            },
            running: running.iter().take(MAX_LISTED).cloned().collect(),
            leading: leading.iter().take(MAX_LISTED).cloned().collect(),
            is_live: *is_live,
            desktop: desktop.as_ref().map(|desktop| standing(&places, desktop)),
            engine: self.crew.engine_of(who).map(words::engine),
            family_rests: family_rests
                .iter()
                .take(MAX_FAMILIES)
                .map(|rest| phone::CrewFamilyRest {
                    family: places.plain_line(&rest.family, MAX_FAMILY_CHARS),
                    until: rest.until,
                })
                .collect(),
        })
    }
}

fn plain(places: &Places, detail: Option<&str>) -> Option<String> {
    detail
        .map(|detail| places.plain(detail, CREW_LINE_BYTES))
        .filter(|detail| !detail.is_empty())
}

fn standing(places: &Places, sign_in: &CrewWorkerSignIn) -> phone::CrewStanding {
    let CrewWorkerSignIn {
        state,
        until,
        problem,
        detail,
        windows,
        holds_new_starts,
    } = sign_in;
    phone::CrewStanding {
        state: words::worker_state(*state),
        until: *until,
        problem: problem.map(words::problem_as_is),
        detail: plain(places, detail.as_deref()),
        windows: windows.iter().take(MAX_WINDOWS).map(quota).collect(),
        holds_new_starts: *holds_new_starts,
    }
}

fn quota(reading: &TeamQuotaReading) -> phone::CrewQuota {
    let TeamQuotaReading {
        window,
        minutes,
        name,
        source,
        used_percent,
        resets_at,
        is_limited,
        is_stale,
        observed_at,
        runs_out_at,
    } = reading;
    phone::CrewQuota {
        window: words::quota_window(*window),
        minutes: *minutes,
        name: name.as_deref().map(name_of),
        source: source.map(words::quota_source),
        used_percent: *used_percent,
        resets_at: *resets_at,
        is_limited: *is_limited,
        is_stale: *is_stale,
        observed_at: *observed_at,
        runs_out_at: *runs_out_at,
    }
}

pub(crate) fn host_usage(usage: &HostUsage) -> phone::CrewHostUsage {
    let HostUsage {
        memory_total,
        memory_available,
        memory_reserve,
        cpu_percent,
        agents_running,
        tasks_waiting_for_memory,
        observed_at,
    } = usage;
    phone::CrewHostUsage {
        memory_total: *memory_total,
        memory_available: *memory_available,
        memory_reserve: *memory_reserve,
        cpu_percent: cpu_percent.map(percent),
        agents_running: *agents_running,
        tasks_waiting_for_memory: *tasks_waiting_for_memory,
        observed_at: *observed_at,
    }
}

/// Whole, 0 to 100; what is not a number is 0.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "held to 0–100 first"
)]
fn percent(share: f64) -> u8 {
    if share.is_nan() {
        return 0;
    }
    share.round().clamp(0.0, 100.0) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_share_is_whole_and_within_a_hundred() {
        assert_eq!(percent(41.6), 42);
        assert_eq!(percent(-1.0), 0);
        assert_eq!(percent(140.0), 100);
        assert_eq!(percent(f64::NAN), 0);
    }
}
