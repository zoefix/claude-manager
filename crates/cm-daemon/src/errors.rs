//! Turning internal failures into protocol errors. Details of unexpected failures are logged
//! here; clients only learn that something went wrong.

use std::error::Error;
use std::fmt;

use cm_model::{
    BackupPassword, BackupPasswordProblem, ClaudeVersion, HardwareError, ValidationError,
};
use cm_platform::{FolderError, SecretError};
use cm_proto::{ApiError, ErrorCode};
use cm_store::StoreError;

/// Displays an error followed by its causes, for logs.
pub(crate) struct Chain<'a>(pub &'a (dyn Error + 'static));

impl fmt::Display for Chain<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)?;
        let mut source = self.0.source();
        while let Some(cause) = source {
            write!(f, ": {cause}")?;
            source = cause.source();
        }
        Ok(())
    }
}

pub(crate) trait IntoApiError {
    fn into_api(self) -> ApiError;
}

/// For `map_err`: `.map_err(api)?`
pub(crate) fn api<E: IntoApiError>(error: E) -> ApiError {
    error.into_api()
}

/// What a client sent for the Claude Code release to hold an account to: the release, or
/// `None` for the latest (`latest` or nothing at all).
pub(crate) fn claude_version_choice(text: &str) -> Result<Option<ClaudeVersion>, ApiError> {
    ClaudeVersion::parse_choice(text).map_err(|problem| ApiError::claude_version(text, problem))
}

/// A release a client named to hold an account to; surrounding spaces don't count.
pub(crate) fn claude_version(text: &str) -> Result<ClaudeVersion, ApiError> {
    ClaudeVersion::parse(text.trim()).map_err(|problem| ApiError::claude_version(text, problem))
}

/// Logs an unexpected failure and returns a generic `internal` error.
pub(crate) fn internal(context: &str, error: &(dyn Error + 'static)) -> ApiError {
    tracing::error!(error = %Chain(error), "{context}");
    ApiError::internal(context)
}

/// The proxy came with an imported account copy: it can't be changed, removed or reused.
pub(crate) fn proxy_managed() -> ApiError {
    ApiError::new(
        ErrorCode::ProxyManaged,
        "the proxy is managed by the company and can't be changed here",
    )
}

/// The account, named by its command, has no proxy, so it cannot go online.
pub(crate) fn proxy_not_set(account: &str) -> ApiError {
    ApiError::new(ErrorCode::ProxyNotSet, "the account has no proxy").with_param("account", account)
}

impl IntoApiError for StoreError {
    fn into_api(self) -> ApiError {
        match self {
            Self::NameTaken(name) => ApiError::new(
                ErrorCode::NameTaken,
                format!("the name {name:?} is already in use"),
            )
            .with_param("name", name),
            Self::NotFound { what, id } => ApiError::not_found(what, id),
            Self::PortForwardLimit => {
                ApiError::invalid_request("at most 64 TCP forwarding rules are supported")
                    .with_param("reason", "too_many_rules")
            }
            Self::ConversationLabelLimit => ApiError::invalid_request(
                "an account keeps at most 2000 conversation titles and pins",
            )
            .with_param("reason", "too_many_labels"),
            Self::ProxyInUse { commands, .. } => ApiError::new(
                ErrorCode::ProxyInUse,
                format!("the proxy is used by {} account(s)", commands.len()),
            )
            .with_param("accounts", commands.join(", ")),
            Self::ProxyInUseBySshServers { servers } => ApiError::new(
                ErrorCode::ProxyInUse,
                format!("the proxy is used by {} SSH server(s)", servers.len()),
            )
            .with_param("servers", servers.join(", ")),
            Self::ProxyInUseByProxies { proxies } => ApiError::new(
                ErrorCode::ProxyInUse,
                format!(
                    "{} other proxy server(s) go through this one",
                    proxies.len()
                ),
            )
            .with_param("proxies", proxies.join(", ")),
            Self::SshServerInUse { servers } => ApiError::new(
                ErrorCode::SshServerInUse,
                format!("{} SSH server(s) connect through this one", servers.len()),
            )
            .with_param("name", servers.first().map_or("", String::as_str))
            .with_param("names", servers.join(", ")),
            // The store's triggers keep a hidden proxy with its own account.
            Self::Sqlite(rusqlite::Error::SqliteFailure(_, Some(message)))
                if message == "proxy_managed" =>
            {
                proxy_managed()
            }
            other => internal("database failure", &other),
        }
    }
}

impl IntoApiError for ValidationError {
    fn into_api(self) -> ApiError {
        let message = self.to_string();
        match self {
            Self::Name { name, problem } => ApiError::new(ErrorCode::InvalidName, message)
                .with_param("name", name)
                .with_param("reason", problem.code()),
            Self::Host { host, .. } => {
                ApiError::new(ErrorCode::InvalidHost, message).with_param("host", host)
            }
            Self::Port => ApiError::new(ErrorCode::InvalidPort, message),
            Self::Resources { field, min, max } => {
                ApiError::new(ErrorCode::InvalidResources, message)
                    .with_param("field", field.code())
                    .with_param("min", min)
                    .with_param("max", max)
            }
            Self::DiskShrink { current_gib } => ApiError::new(ErrorCode::InvalidResources, message)
                .with_param("field", "diskGib")
                .with_param("current", current_gib),
            Self::Timezone { name, .. } => {
                ApiError::new(ErrorCode::InvalidTimezone, message).with_param("timezone", name)
            }
            Self::Locale(locale) => {
                ApiError::new(ErrorCode::InvalidLocale, message).with_param("locale", locale)
            }
            Self::ProxyLocation => ApiError::invalid_request(message),
            Self::Credentials(_) => ApiError::invalid_request(message),
            Self::Preference(key) => ApiError::invalid_request(message).with_param("key", key),
            Self::BackupPassword(BackupPasswordProblem::TooShort) => {
                ApiError::new(ErrorCode::BackupPasswordTooShort, message)
                    .with_param("min", BackupPassword::MIN_CHARS)
            }
            Self::BackupPassword(BackupPasswordProblem::TooLong) => {
                ApiError::invalid_request(message).with_param("max", BackupPassword::MAX_BYTES)
            }
        }
    }
}

impl IntoApiError for HardwareError {
    fn into_api(self) -> ApiError {
        let message = self.to_string();
        match self {
            Self::Field { field, .. } => {
                ApiError::invalid_request(message).with_param("field", field)
            }
            Self::UnknownPreset(preset) | Self::WrongArch { preset, .. } => {
                ApiError::invalid_request(message).with_param("preset", preset)
            }
            Self::Catalog(_) => {
                tracing::error!(error = %Chain(&self), "invalid hardware catalog");
                ApiError::internal("the hardware catalog is unavailable")
            }
        }
    }
}

impl IntoApiError for SecretError {
    fn into_api(self) -> ApiError {
        match &self {
            Self::Denied(_) => {
                tracing::warn!(error = %Chain(&self), "keychain access denied");
                ApiError::new(ErrorCode::KeychainDenied, self.to_string())
            }
            Self::Failed(_) | Self::Malformed(_) | Self::TooLarge { .. } | Self::Damaged => {
                tracing::error!(error = %Chain(&self), "keychain failure");
                ApiError::new(ErrorCode::KeychainFailed, self.to_string())
            }
        }
    }
}

impl IntoApiError for FolderError {
    fn into_api(self) -> ApiError {
        let message = self.to_string();
        let cause = crate::folder_health::cause_of(&self);
        let errno = self.os_error().map(cm_platform::os_error_code);
        let error =
            match self {
                Self::Missing { path, .. } => ApiError::new(ErrorCode::FolderMissing, message)
                    .with_param("path", path.display()),
                Self::NotADirectory { path } => ApiError::new(ErrorCode::NotADirectory, message)
                    .with_param("path", path.display()),
                Self::AccessDenied { path, .. } => {
                    ApiError::new(ErrorCode::FolderAccessDenied, message)
                        .with_param("path", path.display())
                }
                Self::NotUtf8 { path } => ApiError::new(ErrorCode::FolderForbidden, message)
                    .with_param("path", path.display()),
                other @ Self::Io { .. } => return internal("could not inspect a folder", &other),
            };
        crate::folder_health::explained(error, cause, errno.as_deref())
    }
}

impl IntoApiError for tokio::task::JoinError {
    fn into_api(self) -> ApiError {
        internal("a background task failed", &self)
    }
}

impl IntoApiError for serde_json::Error {
    fn into_api(self) -> ApiError {
        internal("could not encode a response", &self)
    }
}
