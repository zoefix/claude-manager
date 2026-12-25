//! An account's Codex as the phones read it (remote.md, Codex): how it stands, whose sign-in it
//! is, masked, and what OpenAI last said of its usage, beside Claude's and never added to it. All
//! of it is as last seen, also while the account's Linux is off.

use cm_proto::{CodexQuota, CodexQuotaWindow, CodexSetup, CodexSignIn, CodexStatus};
use cm_remote::api::{
    AccountCodex, AccountIdentity, AccountQuota, CODEX_WORKSPACE, CodexStanding,
    NEARLY_FULL_WEEKLY_PERCENT, QuotaSpan, QuotaState, QuotaWindow, mask_email,
};
use jiff::{SignedDuration, Timestamp};

use super::alerts::codex_kind;

/// How long a window counts that says no reset, as Claude's do.
const UNDATED: SignedDuration = SignedDuration::from_mins(30);

pub(crate) fn standing_of(status: &CodexStatus) -> CodexStanding {
    match (&status.setup, &status.sign_in) {
        (CodexSetup::Waiting | CodexSetup::Installing { .. }, _) => CodexStanding::SettingUp,
        (CodexSetup::Failed { .. }, _) => CodexStanding::Failed,
        (CodexSetup::Ready, CodexSignIn::Unread) => CodexStanding::Unread,
        (CodexSetup::Ready, CodexSignIn::SignedOut | CodexSignIn::LeftBehind) => {
            CodexStanding::SignedOut
        }
        (CodexSetup::Ready, CodexSignIn::SignedIn { .. }) => CodexStanding::Ready,
        (CodexSetup::Ready, CodexSignIn::Ended { .. }) => CodexStanding::SignInEnded,
        (CodexSetup::Ready, CodexSignIn::Unknown) | (CodexSetup::Unknown, _) => {
            CodexStanding::Unknown
        }
    }
}

pub(super) fn codex_of(
    status: &CodexStatus,
    quota: Option<&CodexQuota>,
    now: Timestamp,
) -> AccountCodex {
    let (email, plan, is_key) = match &status.sign_in {
        CodexSignIn::SignedIn {
            email,
            plan,
            is_key,
        } => (email.as_deref(), plan.as_deref(), *is_key),
        CodexSignIn::Ended { email } => (email.as_deref(), None, false),
        CodexSignIn::Unread
        | CodexSignIn::SignedOut
        | CodexSignIn::LeftBehind
        | CodexSignIn::Unknown => (None, None, false),
    };
    AccountCodex {
        standing: standing_of(status),
        identity: email.map(|email| AccountIdentity {
            masked: mask_email(email),
        }),
        plan: plan
            .filter(|_| !is_key)
            .map(|plan| cm_remote::fit_text(plan, cm_remote::MAX_NAME_LEN)),
        is_key,
        quota: quota
            .filter(|_| !is_key)
            .map(|quota| quota_of(quota, now))
            .unwrap_or_default(),
    }
}

/// What `quota` comes to at `now`. A window counts until it starts afresh.
fn quota_of(quota: &CodexQuota, now: Timestamp) -> AccountQuota {
    let Some(read_at) = quota.read_at else {
        return AccountQuota::default();
    };
    let is_recent = read_at + UNDATED > now;
    let is_full = |window: &CodexQuotaWindow| window.percent >= 100;
    let is_plans_limit = quota.is_reached && !quota.is_workspace_limit;
    let mut windows: Vec<QuotaWindow> = Vec::new();
    for window in &quota.windows {
        if !window.resets_at.map_or(is_recent, |at| at > now) {
            continue;
        }
        let kind = codex_kind(window.kind);
        let window = QuotaWindow {
            kind: kind.to_owned(),
            span: QuotaSpan::of_kind(kind),
            model: None,
            used_percent: Some(window.percent),
            resets_at: window.resets_at,
            is_limited: is_plans_limit && is_full(window),
            observed_at: read_at,
        };
        // A phone tells them apart by their names: of two that share one, the fuller counts.
        match windows.iter_mut().find(|other| other.kind == window.kind) {
            Some(other) if other.used_percent >= window.used_percent => {}
            Some(other) => *other = window,
            None => windows.push(window),
        }
    }
    if quota.is_workspace_limit {
        windows.push(QuotaWindow {
            kind: CODEX_WORKSPACE.to_owned(),
            span: QuotaSpan::of_kind(CODEX_WORKSPACE),
            model: None,
            used_percent: None,
            resets_at: None,
            is_limited: true,
            observed_at: read_at,
        });
    }
    // The one with no end outlasts the others.
    let limited = windows
        .iter()
        .filter(|window| window.is_limited)
        .max_by_key(|window| (window.resets_at.is_none(), window.resets_at));
    // They come by their length, and of two nearly full the longer one lasts longer.
    let nearly_full = windows.iter().rev().find(|window| is_nearly_full(window));
    // Codex says that a limit is reached, and none of its windows is the one.
    let is_nameless_limit = is_plans_limit && is_recent && !quota.windows.iter().any(is_full);
    let (state, decides) = match (limited, nearly_full) {
        (Some(limited), _) => (QuotaState::Limited, Some(limited)),
        (None, _) if is_nameless_limit => (QuotaState::Limited, None),
        (None, Some(nearly_full)) => (QuotaState::NearlyFull, Some(nearly_full)),
        (None, None) if windows.is_empty() => (QuotaState::Unknown, None),
        (None, None) => (QuotaState::Available, None),
    };
    AccountQuota {
        state,
        window: decides.map(|window| window.kind.clone()),
        until: decides.and_then(|window| window.resets_at),
        windows,
    }
}

/// One of a length that has no line of its own goes by the week's, as it does for the crew.
fn is_nearly_full(window: &QuotaWindow) -> bool {
    let line = window.span.nearly_full_percent();
    window
        .used_percent
        .is_some_and(|used| used >= line.unwrap_or(NEARLY_FULL_WEEKLY_PERCENT))
}

#[cfg(test)]
#[path = "codex_tests.rs"]
mod tests;
