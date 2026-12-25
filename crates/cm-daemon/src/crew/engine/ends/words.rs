//! The words that say why a run ended, as the programs and providers put them; all matched
//! without regard to case.

pub(super) const OPEN_ELSEWHERE: &[&str] = &[
    "already has an active writer",
    "failed to acquire thread writer lock",
    "thread-store conflict",
];

pub(super) const CONTEXT_FULL: &[&str] = &[
    "prompt is too long",
    "context_length_exceeded",
    "context window",
];

/// What repeated errors say when the network was the cause.
pub(super) const NETWORK: &[&str] = &[
    "network",
    "econnreset",
    "etimedout",
    "econnrefused",
    "enotfound",
    "eai_again",
    "socket hang up",
    "fetch failed",
    "connection error",
    "connection reset",
    "connection refused",
    "connection closed",
    "stream disconnected",
    "could not resolve host",
];

/// `EMFILE`: through the shared folders, the files Linux has open at once count against what
/// Claude Manager lets each account's Linux have (`docs/vm.md`), well before Linux's own limit.
pub(super) const OPEN_FILES: &[&str] = &["too many open files", "emfile"];

pub(super) const DISK_FULL: &[&str] = &[
    "no space left on device",
    "enospc",
    "disk quota exceeded",
    "not enough space on the disk",
];

pub(super) const SIGNED_OUT: &[&str] = &[
    "/login",
    "invalid api key",
    "not logged in",
    "not signed in",
    "please log in",
    "please sign in",
    "sign in again",
    "login required",
    "authentication_error",
    "not authenticated",
    "oauth token has expired",
    "oauth session expired",
    "access token could not be refreshed",
    "refresh token was already used",
    "codex login",
    "401 unauthorized",
    "please set an auth method",
    "gemini_api_key",
    // Catalog CLIs (`team::agents::catalog`): Kimi Code, Crush, Goose, Copilot CLI, Cursor CLI.
    "no model configured",
    "no providers configured",
    "no provider configured",
    "missing_credential",
    "no api key",
    "no authentication information found",
    "[unauthenticated]",
];

/// Claude Code says so of a rate limit of the service itself: "Server is temporarily limiting
/// requests (not your usage limit) · …".
pub(super) const NOT_THE_PLANS: &str = "not your usage limit";

/// The plan's limits; a rate limit of the service itself (429) passes within minutes.
pub(super) const LIMIT: &[&str] = &[
    "usage limit",
    "usage_limit_reached",
    "limit reached",
    "hit your limit",
    "you've hit your",
    "you\u{2019}ve hit your",
    "out of extra usage",
    // What newer versions of Claude Code call that, an organization's too.
    "out of usage credits",
    "credit balance is too low",
    "quota exceeded",
    // Antigravity: "Individual quota reached. … Resets in 127h14m10s."
    "quota reached",
    // Gemini CLI: "You have exhausted your capacity on this model. Your quota will reset after …"
    "exhausted your capacity",
    "exhausted your daily quota",
];

pub(super) const REFUSED: &[&str] = &[
    "flagged for possible cybersecurity",
    "content was flagged",
    "was flagged as potentially",
    "violate our usage policy",
    "violates our usage polic",
    "violating our usage policy",
    "cyber_policy",
    "invalid_prompt",
    "content_filter",
    "content policy",
    "prohibited_content",
    "blocked by safety",
    "blocked due to safety",
    "misalignment policy violation",
    // The model itself: the same request is refused again.
    "model_not_found",
    "is not supported when using codex",
    "prompt is too long",
    "context_length_exceeded",
    "exceeds the context window",
    "ran out of room in the model's context window",
];

pub(super) const CONVERSATION_GONE: &[&str] = &[
    "no conversation found",
    "no rollout found",
    "no saved session found",
    "conversation not found",
    "session not found",
    "invalid session identifier",
];

/// Besides what [`crate::team::recovery::is_transient`] finds.
pub(super) const PASSING: &[&str] = &[
    NOT_THE_PLANS,
    "not_found (code 404)",
    "404 not found",
    "status 404",
    "http 404",
    "rate limit",
    "rate_limit",
    "429",
    "resource_exhausted",
    "at capacity",
    "no capacity",
    "(code 5",
    "deadline_exceeded",
    "longer than a minute",
    "took longer than",
    "reconnecting",
    "network",
];
