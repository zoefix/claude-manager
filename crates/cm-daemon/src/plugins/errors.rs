//! The daemon's errors as plugins see them: one of six codes, with the daemon's own code and
//! its details kept for those who want them.

use cm_plugin_channel::{ApiError, ErrorCode};

const NOT_FOUND: &[&str] = &["not_found", "folder_missing"];

const DENIED: &[&str] = &[
    "folder_forbidden",
    "folder_access_denied",
    "keychain_denied",
    "account_copy_restricted",
    "ssh_access_disabled",
    "user_banned",
    // Only the person trusts a folder (`chat::runner::plugin_start`).
    "folder_not_trusted",
];

const UNAVAILABLE: &[&str] = &[
    "unavailable",
    "busy",
    "chat_limit_reached",
    "conversations_not_mounted",
    "cancelled",
    "disconnected",
    "incompatible_version",
    "virtualization_unavailable",
    "vm_start_failed",
    "vm_crashed",
    "guest_unreachable",
    "timezone_not_set",
    "not_enough_disk",
    "instance_not_running",
    "claude_not_installed",
    "claude_version_unavailable",
    "claude_version_switch_failed",
    "component_missing",
    "download_failed",
    "proxy_unreachable",
    "proxy_auth_failed",
    "proxy_rejected",
    "proxy_timeout",
    "proxy_core_failed",
    "proxy_front_unreachable",
    "proxy_exit_unreachable",
    "proxy_exit_no_internet",
    "proxy_location_unknown",
    "exit_ip_unavailable",
    "folder_unresponsive",
    "gui_unavailable",
    "browser_core_damaged",
    "auth_required",
    "server_unreachable",
    "update_required",
    "login_expired",
    "engine_not_authorized",
    "engine_signed_out",
    "provider_missing",
    "codex_not_installed",
    "codex_server_failed",
    "codex_signed_out",
    "codex_settings_broken",
    "codex_sign_in_timed_out",
    "codex_device_code_off",
    "codex_not_removed",
    "claude_not_removed",
    "keychain_failed",
    "ssh_client_missing",
    "ssh_connect_failed",
    "ssh_auth_failed",
    "ssh_key_install_failed",
    "file_in_use",
    "desktop_unsupported",
    "desktop_install_failed",
    "desktop_keyring_failed",
];

/// Why the daemon refuses a plugin what only the person, or another, may do (`crew::asker`).
const NOT_THE_PLUGINS: &[&str] = &[
    "only_the_person",
    "not_its_pause",
    "not_its_hold",
    "not_its_conversation",
    "folder_not_picked",
];

/// `error` from the daemon's methods, for a plugin.
pub(crate) fn from_daemon(error: cm_proto::ApiError) -> ApiError {
    let app_code = error.code.as_str();
    let is_not_the_plugins = error
        .param("reason")
        .is_some_and(|reason| NOT_THE_PLUGINS.contains(&reason));
    let code = match app_code {
        "internal" => ErrorCode::Internal,
        "rate_limited" => ErrorCode::RateLimited,
        "invalid_request" if is_not_the_plugins => ErrorCode::Denied,
        code if NOT_FOUND.contains(&code) => ErrorCode::NotFound,
        code if DENIED.contains(&code) => ErrorCode::Denied,
        code if UNAVAILABLE.contains(&code) => ErrorCode::Unavailable,
        _ => ErrorCode::Invalid,
    };
    let retry_after_ms = (code == ErrorCode::RateLimited).then(|| {
        error
            .params
            .get("retryAfter")
            .and_then(|seconds| seconds.parse::<u64>().ok())
            .map_or(1000, |seconds| seconds.saturating_mul(1000))
    });
    ApiError {
        code,
        message: error.message,
        app_code: Some(app_code.to_owned()),
        params: error.params,
        retry_after_ms,
    }
}

#[cfg(test)]
mod tests {
    use cm_proto::ErrorCode as DaemonCode;
    use pretty_assertions::assert_eq;

    use super::*;

    #[test]
    fn what_only_the_person_may_do_is_denied_with_its_reason() {
        let error = from_daemon(
            cm_proto::ApiError::invalid_request("only the person lands a goal")
                .with_param("reason", "only_the_person"),
        );
        assert_eq!(error.code, ErrorCode::Denied);
        assert_eq!(error.app_code.as_deref(), Some("invalid_request"));
        assert_eq!(
            error.params.get("reason").map(String::as_str),
            Some("only_the_person")
        );
        let other = from_daemon(
            cm_proto::ApiError::invalid_request("not now").with_param("reason", "not_now"),
        );
        assert_eq!(other.code, ErrorCode::Invalid);
    }

    #[test]
    fn the_daemons_code_stays_with_its_details() {
        let error = from_daemon(
            cm_proto::ApiError::new(DaemonCode::ProxyInUse, "the proxy is in use")
                .with_param("accounts", 2),
        );
        assert_eq!(error.code, ErrorCode::Invalid);
        assert_eq!(error.app_code.as_deref(), Some("proxy_in_use"));
        assert_eq!(error.params.get("accounts").map(String::as_str), Some("2"));
        assert_eq!(error.retry_after_ms, None);
    }

    #[test]
    fn each_kind_of_failure_has_its_code() {
        let cases = [
            (DaemonCode::NotFound, ErrorCode::NotFound),
            (DaemonCode::InstanceNotRunning, ErrorCode::Unavailable),
            (DaemonCode::KeychainDenied, ErrorCode::Denied),
            (DaemonCode::FolderNotTrusted, ErrorCode::Denied),
            (DaemonCode::ChatLimitReached, ErrorCode::Unavailable),
            (DaemonCode::ProviderMissing, ErrorCode::Unavailable),
            (DaemonCode::CodexNotInstalled, ErrorCode::Unavailable),
            (DaemonCode::Internal, ErrorCode::Internal),
            (DaemonCode::InvalidRequest, ErrorCode::Invalid),
        ];
        for (daemon, plugin) in cases {
            assert_eq!(
                from_daemon(cm_proto::ApiError::new(daemon, "x")).code,
                plugin,
                "{daemon:?}"
            );
        }
        let limited = from_daemon(
            cm_proto::ApiError::new(DaemonCode::RateLimited, "slow").with_param("retryAfter", 3),
        );
        assert_eq!(
            (limited.code, limited.retry_after_ms),
            (ErrorCode::RateLimited, Some(3000))
        );
    }

    #[test]
    fn every_listed_code_is_one_of_the_daemons() {
        let known: Vec<&str> = DaemonCode::ALL.iter().map(|code| code.as_str()).collect();
        for code in NOT_FOUND.iter().chain(DENIED).chain(UNAVAILABLE) {
            assert!(known.contains(code), "{code}");
        }
    }
}
