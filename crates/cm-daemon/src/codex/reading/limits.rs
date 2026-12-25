//! What OpenAI says of the usage of the account Codex is signed in with: the answer to
//! `account/rateLimits/read`, with what each `account/rateLimits/updated` after it changed.

use cm_proto::{CodexQuota, CodexQuotaWindow, CodexWindowKind};
use jiff::Timestamp;
use serde_json::Value;

use super::plan;
use crate::team::agent_quota::codex_server::{
    PLACES, WindowFields, bucket_of, fullest, says_reached,
};
use crate::team::agent_quota::window::{percent, runs_on_credits};

/// The usage as last told. A window goes by its length, never by its place in the answer.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Limits {
    windows: Vec<Window>,
    plan: Option<String>,
    /// Credits left carry the account past the limits of its plan.
    is_on_credits: bool,
    /// The limit Codex says is reached, whatever the shares.
    reached: Option<Limit>,
    /// The account spent what its workspace lets it.
    is_spent: bool,
}

#[derive(Debug, Clone, PartialEq)]
struct Window {
    /// Which of [`PLACES`] it was last told in; `None` once another window is told there.
    place: Option<usize>,
    minutes: Option<u32>,
    used: f64,
    resets_at: Option<Timestamp>,
    /// It was the fullest when Codex last said that a limit is reached: it must be the one.
    ran_out: Option<RanOut>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct RanOut {
    /// When it was to start afresh, by what Codex said then.
    until: Option<Timestamp>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Limit {
    /// One of the windows.
    Plan,
    /// One the workspace set, which credits do not get past.
    Workspace,
}

impl Limits {
    /// The answer to `account/rateLimits/read`; `None` when it says nothing of the account's own
    /// limits.
    pub(crate) fn read(answer: &Value) -> Option<Self> {
        let bucket = bucket_of(answer)?;
        let mut limits = Self::default();
        limits.merge(answer, bucket);
        Some(limits)
    }

    /// Takes in an `account/rateLimits/updated`, and says whether it changed anything: most do
    /// not. What it leaves out or empty stays as it was.
    ///
    /// A limit Codex said is reached stays so: neither a share nor a reset time says that it is
    /// over. The next whole answer does ([`Self::read`]), or that window's own end once a later
    /// one was told.
    pub(crate) fn update(&mut self, params: &Value) -> bool {
        let Some(bucket) = bucket_of(params) else {
            return false;
        };
        let before = self.clone();
        self.merge(params, bucket);
        *self != before
    }

    /// As clients see it, told at `read_at`.
    pub(crate) fn quota(&self, read_at: Timestamp) -> CodexQuota {
        let mut windows: Vec<CodexQuotaWindow> = self
            .windows
            .iter()
            .map(|window| CodexQuotaWindow {
                kind: CodexWindowKind::of(window.minutes),
                percent: if window.has_run_out(read_at) && !self.is_on_credits {
                    100
                } else {
                    percent(window.used)
                },
                // A reset that was over by then is that of the window before.
                resets_at: window.resets_at.filter(|at| *at > read_at),
                minutes: window.minutes,
            })
            .collect();
        windows.sort_by_key(|window| (window.minutes.is_none(), window.minutes));
        CodexQuota {
            windows,
            is_reached: self.is_workspace_limit() || self.is_plans_limit(read_at),
            is_workspace_limit: self.is_workspace_limit(),
            plan: self.plan.clone(),
            read_at: Some(read_at),
        }
    }

    fn is_workspace_limit(&self) -> bool {
        self.is_spent || self.reached == Some(Limit::Workspace)
    }

    fn is_plans_limit(&self, now: Timestamp) -> bool {
        let is_over = self.windows.iter().any(|window| window.is_over(now));
        let is_reached = self.reached.is_some() && !is_over;
        let is_any_full = self.windows.iter().any(|window| window.used >= 100.0);
        !self.is_on_credits && (is_reached || is_any_full)
    }

    fn merge(&mut self, said: &Value, bucket: &Value) {
        let mut told = Vec::new();
        for (place, key) in PLACES.into_iter().enumerate() {
            let Some(fields) = bucket.get(key).map(WindowFields::of) else {
                continue;
            };
            let is_told_twice = fields.minutes.is_some() && told.contains(&fields.minutes);
            if !is_told_twice {
                told.push(fields.minutes);
                self.merge_window(place, fields);
            }
        }
        // More windows than there are places: those told in none are from before a change of plan.
        if self.windows.len() > PLACES.len() {
            self.windows.retain(|window| window.place.is_some());
        }
        let text = |key: &str| bucket.get(key).and_then(Value::as_str);
        if let Some(plan) = text("planType").and_then(plan) {
            self.plan = Some(plan);
        }
        if let Some(credits) = bucket.get("credits").filter(|credits| credits.is_object()) {
            self.is_on_credits = runs_on_credits(Some(credits));
        }
        if let Some(Value::Bool(is_spent)) = bucket.get("spendControlReached") {
            self.is_spent = *is_spent;
        }
        if text("rateLimitReachedType").is_some_and(|limit| limit.starts_with("workspace_")) {
            self.reached = Some(Limit::Workspace);
        } else if says_reached(said, bucket) {
            self.reached = Some(Limit::Plan);
            let shares = self
                .windows
                .iter()
                .map(|window| (window.used, window.minutes));
            let ran_out = fullest(shares);
            for (at, window) in self.windows.iter_mut().enumerate() {
                let until = window.resets_at;
                window.ran_out = (ran_out == Some(at)).then_some(RanOut { until });
            }
        }
    }

    fn merge_window(&mut self, place: usize, fields: WindowFields) {
        let find = |is_it: &dyn Fn(&Window) -> bool| self.windows.iter().position(is_it);
        let of_that_length = fields
            .minutes
            .and_then(|minutes| find(&|window| window.minutes == Some(minutes)));
        // A length may be left out, or told only later.
        let known = of_that_length.or_else(|| {
            find(&|window| {
                let is_nameless = fields.minutes.is_none() || window.minutes.is_none();
                window.place == Some(place) && is_nameless
            })
        });
        let at = match (known, fields.used) {
            (Some(at), _) => at,
            (None, Some(used)) => {
                self.windows.push(Window {
                    place: None,
                    minutes: None,
                    used,
                    resets_at: None,
                    ran_out: None,
                });
                self.windows.len() - 1
            }
            (None, None) => return,
        };
        for window in &mut self.windows {
            if window.place == Some(place) {
                window.place = None;
            }
        }
        let window = &mut self.windows[at];
        window.place = Some(place);
        window.minutes = fields.minutes.or(window.minutes);
        window.used = fields.used.unwrap_or(window.used);
        window.resets_at = fields.resets_at.or(window.resets_at);
    }
}

impl Window {
    /// Whether it ran out, and has not started afresh since.
    fn has_run_out(&self, now: Timestamp) -> bool {
        self.ran_out.is_some() && !self.is_over(now)
    }

    /// Whether what it had run out of is over: it was to end by `now`, and Codex told of a later
    /// end since.
    fn is_over(&self, now: Timestamp) -> bool {
        let until = self.ran_out.and_then(|ran_out| ran_out.until);
        until.is_some_and(|until| until <= now && self.resets_at > Some(until))
    }
}

#[cfg(test)]
#[path = "limits_tests.rs"]
mod tests;
