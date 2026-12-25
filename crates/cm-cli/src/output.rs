//! How results and errors look in the terminal. Colors follow NO_COLOR and whether the
//! stream is a terminal.

use std::path::{Path, PathBuf};

use anstyle::{AnsiColor, Style};
use cm_model::Provider;
use cm_proto::catalog::{ErrorText, describe};
use cm_proto::{ApiError, ErrorCode};
use serde::Serialize;
use unicode_width::UnicodeWidthStr;

use crate::app::Failure;
use crate::i18n::Texts;

pub(crate) const BOLD: Style = Style::new().bold();
pub(crate) const DIM: Style = Style::new().dimmed();
pub(crate) const WARN: Style = AnsiColor::Yellow.on_default();
pub(crate) const BAD: Style = AnsiColor::Red.on_default().bold();
pub(crate) const GOOD: Style = AnsiColor::Green.on_default();

/// Prints an error from the daemon as "what happened" plus "how to fix it".
pub(crate) fn print_error(texts: Texts, error: &ApiError) {
    let text = error_text(texts, error);
    let label = texts.get("error.label");
    anstream::eprintln!("{BAD}{label}{BAD:#}{}", text.title);
    if !text.hint.is_empty() {
        anstream::eprintln!("{}", text.hint);
    }
    tracing_detail(error);
}

/// The catalog's text, more exact where the daemon says more about a proxy, Codex's settings or
/// what an account keeps.
fn error_text(texts: Texts, error: &ApiError) -> ErrorText {
    let mut text = describe(error, texts.language());
    match error.code {
        ErrorCode::ProxyLinkInvalid => refused_proxy(texts, error, text),
        ErrorCode::ProxyFrontInvalid => refused_front(texts, error, text),
        ErrorCode::ProxyFrontUnreachable | ErrorCode::ProxyExitUnreachable
            if error.param("front").is_none() =>
        {
            pasted_front(texts, error)
        }
        ErrorCode::ProxyInUse => {
            if let Some(proxies) = error.param("proxies") {
                text.hint = texts.format("proxy.in_use_by_proxies", &[("proxies", &proxies)]);
            }
            text
        }
        ErrorCode::CodexSettingsBroken => match error.param("server") {
            // No file is wrong by itself: two of them reach a server of one name differently.
            Some(server) => ErrorText {
                title: texts.get("codex.same_server").to_owned(),
                hint: texts.format("codex.same_server_hint", &[("server", &server)]),
            },
            None => text,
        },
        ErrorCode::KeychainFailed if error.param("reason") == Some("not_stored") => {
            proxy_not_stored(texts, error)
        }
        ErrorCode::InvalidRequest => refused_removal(texts, error).unwrap_or(text),
        _ => text,
    }
}

/// The Keychain keeps nothing for the proxy, so unlocking it, as the catalog says, does not
/// help. One without a name is the company's, which nobody here can enter again.
fn proxy_not_stored(texts: Texts, error: &ApiError) -> ErrorText {
    match error.param("proxy") {
        Some(proxy) => ErrorText {
            title: texts.format("proxy.not_stored", &[("proxy", &proxy)]),
            hint: texts.get("proxy.not_stored_hint").to_owned(),
        },
        None => ErrorText {
            title: texts.get("proxy.managed_not_stored").to_owned(),
            hint: texts.get("proxy.managed_not_stored_hint").to_owned(),
        },
    }
}

/// Why an account keeps Claude or Codex, in the app's words. Whom it is about is said by the
/// command that asked (`commands::providers`).
fn refused_removal(texts: Texts, error: &ApiError) -> Option<ErrorText> {
    let name = error.param("provider")?;
    let provider = Provider::ALL.into_iter().find(|each| each.name() == name)?;
    let reason = error.param("reason")?;
    let hint = match reason {
        "conversations_running" => format!("hint.{provider}"),
        "crew_member" | "crew_lead" | "only_provider" => "hint".to_owned(),
        _ => return None,
    };
    let untitled = texts.get("edit.untitled_goal");
    let title = error.param("goalTitle").filter(|title| !title.is_empty());
    let goal = title.unwrap_or(untitled);
    let say = |part: &str| {
        let key = format!("providers.remove.refused.{reason}.{part}");
        texts.format(&key, &[("provider", &name), ("goal", &goal)])
    };
    Some(ErrorText {
        title: say("title"),
        hint: say(&hint),
    })
}

/// The catalog is about a link just given, cut short most of the time; a saved proxy is named
/// instead, and what a proxy is refused for is told.
fn refused_proxy(texts: Texts, error: &ApiError, mut text: ErrorText) -> ErrorText {
    if let Some(proxy) = error.param("proxy") {
        text.title = texts.format("proxy.saved_unusable", &[("proxy", &proxy)]);
    }
    text.hint = match (error.param("reason"), error.param("setting")) {
        (Some("forbidden_setting"), Some(setting)) => {
            texts.format("proxy.setting_forbidden", &[("setting", &setting)])
        }
        (Some("environment_value"), Some(setting)) => {
            texts.format("proxy.setting_environment", &[("setting", &setting)])
        }
        (Some("forbidden_mask"), Some(mask)) => {
            texts.format("proxy.mask_forbidden", &[("mask", &mask)])
        }
        (Some(reason), _) => match problem_text(reason) {
            Some(key) => texts.get(key).to_owned(),
            None => return text,
        },
        _ => return text,
    };
    text
}

/// The text for a reason that names no setting.
fn problem_text(reason: &str) -> Option<&'static str> {
    Some(match reason {
        "repeated_setting" => "proxy.setting_repeated",
        "skips_verification" => "proxy.skips_verification",
        "front_missing" => "proxy.front_missing",
        "same_tag" => "proxy.same_tag",
        "front_loop" => "proxy.front_loop",
        "several_proxies" => "proxy.several_proxies",
        "credentials" => "proxy.credentials_wrong",
        "one_server" => "proxy.one_server",
        "front_unclear" => "proxy.front_unclear",
        _ => return None,
    })
}

/// Why a proxy can't go through the one chosen for it.
fn refused_front(texts: Texts, error: &ApiError, mut text: ErrorText) -> ErrorText {
    let proxy = error.param("proxy");
    if proxy.is_none() {
        text.title = texts.get("proxy.route_refused").to_owned();
    }
    text.hint = match (error.param("reason"), proxy, error.param("limit")) {
        (Some("loop"), ..) => texts.get("proxy.route_loop").to_owned(),
        (Some("udp"), ..) => texts.get("proxy.route_udp").to_owned(),
        (Some("too_many"), Some(proxy), Some(limit)) => texts.format(
            "proxy.route_too_many",
            &[("proxy", &proxy), ("limit", &limit)],
        ),
        (Some("servers"), Some(proxy), Some(limit)) => texts.format(
            "proxy.route_servers",
            &[("proxy", &proxy), ("limit", &limit)],
        ),
        (Some("export_size"), Some(proxy), _) => {
            text.title = texts.format("proxy.route_too_large", &[("proxy", &proxy)]);
            texts.format("proxy.route_too_large_hint", &[("proxy", &proxy)])
        }
        _ => return text,
    };
    text
}

/// For a front node pasted together with the proxy, which has no name the catalog could give.
fn pasted_front(texts: Texts, error: &ApiError) -> ErrorText {
    let (title, hint) = match error.code {
        ErrorCode::ProxyFrontUnreachable => (
            "proxy.pasted_front_unreachable",
            "proxy.pasted_front_unreachable_hint",
        ),
        _ => ("proxy.exit_unreachable", "proxy.exit_unreachable_hint"),
    };
    let proxy = error.param("proxy").unwrap_or_default();
    let named = |key| texts.format(key, &[("proxy", &proxy)]);
    ErrorText {
        title: named(title),
        hint: named(hint),
    }
}

/// Prints a message that the command line tool wrote itself.
pub(crate) fn print_problem(texts: Texts, message: &str) {
    let label = texts.get("error.label");
    anstream::eprintln!("{BAD}{label}{BAD:#}{message}");
}

pub(crate) fn print_hint(message: &str) {
    anstream::eprintln!("{DIM}{message}{DIM:#}");
}

/// Prints what the daemon answered as it is, for scripts: the same whatever the language.
pub(crate) fn print_json(value: &impl Serialize) -> Result<(), Failure> {
    let text = serde_json::to_string_pretty(value)
        .map_err(|error| Failure::Api(ApiError::internal(error.to_string())))?;
    println!("{text}");
    Ok(())
}

/// The English message and code, for bug reports; shown only with CM_DEBUG set.
fn tracing_detail(error: &ApiError) {
    if is_debugging() {
        anstream::eprintln!("{DIM}[{}] {}{DIM:#}", error.code, error.message);
    }
}

/// Whether `CM_DEBUG` asks for details meant for bug reports.
pub(crate) fn is_debugging() -> bool {
    cm_client::env_override(cm_client::EnvOverride::Debug).is_some()
}

/// A home-relative spelling for messages, such as `~/Developer/app`.
pub(crate) fn home_relative(path: &str) -> String {
    let home = cm_client::user_home_dir().unwrap_or_else(|_| PathBuf::from("/nonexistent"));
    let shown = shown_path(path);
    match Path::new(&shown).strip_prefix(&home) {
        Ok(relative) if relative.as_os_str().is_empty() => "~".to_owned(),
        Ok(relative) => format!("~{}{}", std::path::MAIN_SEPARATOR, relative.display()),
        Err(_) => shown,
    }
}

/// A stored path as people write it, without the prefix of a canonical Windows path.
pub(crate) fn shown_path(path: &str) -> String {
    cm_platform::without_verbatim_prefix(Path::new(path))
        .display()
        .to_string()
}

/// `text` quoted for a shell command line, when it needs quoting.
pub(crate) fn quoted(text: &str) -> String {
    shlex::try_quote(text).map_or_else(|_| text.to_owned(), |quoted| quoted.into_owned())
}

/// A table whose columns line up, counting wide (CJK) characters as two columns.
pub(crate) struct Table {
    headers: Vec<String>,
    rows: Vec<Vec<String>>,
}

impl Table {
    pub(crate) fn new(headers: Vec<String>) -> Self {
        Self {
            headers,
            rows: Vec::new(),
        }
    }

    pub(crate) fn push(&mut self, row: Vec<String>) {
        self.rows.push(row);
    }

    pub(crate) fn render(&self) -> String {
        let mut widths: Vec<usize> = self.headers.iter().map(|header| header.width()).collect();
        for row in &self.rows {
            for (width, cell) in widths.iter_mut().zip(row) {
                *width = (*width).max(cell.width());
            }
        }
        let mut output = String::new();
        let header = line(&self.headers, &widths);
        output.push_str(&format!("{BOLD}{header}{BOLD:#}\n"));
        for row in &self.rows {
            output.push_str(&line(row, &widths));
            output.push('\n');
        }
        output
    }
}

fn line(cells: &[String], widths: &[usize]) -> String {
    let last = cells.len().saturating_sub(1);
    let mut text = String::new();
    for (index, (cell, width)) in cells.iter().zip(widths).enumerate() {
        text.push_str(cell);
        if index < last {
            text.push_str(&" ".repeat(width.saturating_sub(cell.width()) + 2));
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use cm_model::Language;

    use super::*;

    #[test]
    fn a_proxy_refused_for_a_setting_says_which() {
        let refused = ApiError::new(ErrorCode::ProxyLinkInvalid, "refused");
        for &language in Language::ALL {
            let text = |error: &ApiError| error_text(Texts::new(language), error);
            let general = text(&refused);
            assert_eq!(general, describe(&refused, language));

            let forbidden = refused.clone().with_param("reason", "forbidden_setting");
            assert_eq!(text(&forbidden), general, "no setting to name");
            let named = text(&forbidden.with_param("setting", "domainStrategy"));
            assert_eq!(named.title, general.title);
            assert!(named.hint.contains("domainStrategy"), "{language}");
            for (reason, setting, words) in [
                ("environment_value", "address", &["address", "env:"][..]),
                ("forbidden_mask", "realm", &["realm", "finalmask", "fm"]),
            ] {
                let refused = refused.clone().with_param("reason", reason);
                assert_eq!(text(&refused), general, "nothing to name");
                let hint = text(&refused.with_param("setting", setting)).hint;
                assert!(
                    words.iter().all(|word| hint.contains(word)),
                    "{language}: {hint}"
                );
            }
            for (reason, word) in [
                ("repeated_setting", "Address"),
                ("skips_verification", "allowInsecure"),
                ("front_missing", "outbounds"),
                ("same_tag", "tag"),
                ("front_loop", "dialerProxy"),
                ("several_proxies", "direct"),
                ("credentials", "255"),
                ("one_server", "SOCKS5"),
            ] {
                let hint = text(&refused.clone().with_param("reason", reason)).hint;
                assert!(hint.contains(word), "{language}: {hint}");
                assert_ne!(hint, general.hint, "{language}: {reason}");
            }
            let unclear = refused.clone().with_param("reason", "front_unclear");
            assert_ne!(text(&unclear).hint, general.hint, "{language}");

            let saved = text(&refused.clone().with_param("proxy", "Tokyo"));
            assert!(saved.title.contains("Tokyo"), "{language}");
            assert_eq!(saved.hint, general.hint);
        }
    }

    #[test]
    fn a_proxy_that_is_not_stored_is_asked_for_again() {
        let unreadable = ApiError::new(ErrorCode::KeychainFailed, "unreadable");
        let missing = unreadable.clone().with_param("reason", "not_stored");
        for &language in Language::ALL {
            let text = |error: &ApiError| error_text(Texts::new(language), error);
            let general = describe(&unreadable, language);
            assert_eq!(text(&unreadable), general, "the Keychain itself");
            let named = text(&missing.clone().with_param("proxy", "Tokyo"));
            assert!(named.title.contains("Tokyo"), "{language}: {named:?}");
            assert_ne!(named.hint, general.hint, "{language}");
            let managed = text(&missing);
            assert_ne!(managed.title, general.title, "{language}");
            assert_ne!(managed.hint, named.hint, "{language}");
        }
    }

    #[test]
    fn a_proxy_that_others_go_through_names_them() {
        let used = ApiError::new(ErrorCode::ProxyInUse, "used").with_param("proxy", "Tokyo");
        let by_accounts = used.clone().with_param("accounts", "Work");
        let by_proxies = used.with_param("proxies", "Static US, Static JP");
        for &language in Language::ALL {
            let texts = Texts::new(language);
            assert_eq!(
                error_text(texts, &by_accounts),
                describe(&by_accounts, language)
            );
            let text = error_text(texts, &by_proxies);
            assert!(text.title.contains("Tokyo"), "{language}: {}", text.title);
            assert!(
                text.hint.contains("Static US, Static JP") && !text.hint.contains('{'),
                "{language}: {}",
                text.hint
            );
        }
    }

    #[test]
    fn a_front_that_cannot_be_used_says_why() {
        let unnamed = ApiError::new(ErrorCode::ProxyFrontInvalid, "refused");
        let refused = unnamed.clone().with_param("proxy", "Static");
        for &language in Language::ALL {
            let text = |error: &ApiError| error_text(Texts::new(language), error);
            let general = text(&refused);
            assert_eq!(general, describe(&refused, language));
            let mut hints = vec![general.hint.clone()];
            for (reason, limit, word) in [
                ("loop", None, ""),
                ("too_many", Some("4"), "4"),
                ("servers", Some("8"), "8"),
                ("udp", None, "UDP"),
                ("export_size", None, "Static"),
            ] {
                let mut error = refused.clone().with_param("reason", reason);
                if let Some(limit) = limit {
                    assert_eq!(text(&error), general, "no limit to give");
                    error = error.with_param("limit", limit);
                }
                let told = text(&error);
                assert!(told.title.contains("Static"), "{language}: {reason}");
                assert!(told.hint.contains(word), "{language}: {}", told.hint);
                assert!(!told.hint.contains('{'), "{language}: {}", told.hint);
                assert!(!hints.contains(&told.hint), "{language}: {reason}");
                hints.push(told.hint);
            }
            for reason in ["loop", "too_many", "export_size"] {
                let error = unnamed.clone().with_param("reason", reason);
                let told = text(&error.with_param("limit", 4));
                assert!(
                    !told.title.contains('{') && !told.hint.contains('{'),
                    "{language}: {told:?}"
                );
            }
        }
    }

    #[test]
    fn a_pasted_front_node_has_no_name_to_give() {
        for code in [
            ErrorCode::ProxyFrontUnreachable,
            ErrorCode::ProxyExitUnreachable,
        ] {
            let pasted = ApiError::new(code, "no answer").with_param("proxy", "Static");
            let saved = pasted.clone().with_param("front", "Tokyo");
            for &language in Language::ALL {
                let texts = Texts::new(language);
                assert_eq!(error_text(texts, &saved), describe(&saved, language));
                let told = error_text(texts, &pasted);
                assert!(told.title.contains("Static"), "{language}: {}", told.title);
                assert!(
                    !told.title.contains('{') && !told.hint.contains('{'),
                    "{language}: {told:?}"
                );
            }
        }
    }

    #[test]
    fn settings_of_codexs_that_do_not_combine_name_the_server() {
        let wrong = ApiError::new(ErrorCode::CodexSettingsBroken, "refused")
            .with_param("reason", "config.toml:3:1: invalid key");
        let apart = wrong.clone().with_param("server", "my notes");
        for &language in Language::ALL {
            let texts = Texts::new(language);
            assert_eq!(error_text(texts, &wrong), describe(&wrong, language));
            let told = error_text(texts, &apart);
            assert!(told.hint.contains("my notes"), "{language}: {told:?}");
            assert!(!told.hint.contains("~/.codex"), "{language}: {told:?}");
            assert!(!told.hint.contains('{'), "{language}: {told:?}");
        }
    }

    #[test]
    fn an_account_that_keeps_one_of_the_two_says_which_and_why() {
        let other = ApiError::invalid_request("no such folder").with_param("reason", "elsewhere");
        for &language in Language::ALL {
            let text = |error: &ApiError| error_text(Texts::new(language), error);
            assert_eq!(text(&other), describe(&other, language));
            for provider in Provider::ALL {
                let name = provider.name();
                let mut said = Vec::new();
                for reason in [
                    "conversations_running",
                    "crew_member",
                    "crew_lead",
                    "only_provider",
                ] {
                    let unnamed = ApiError::invalid_request("kept").with_param("reason", reason);
                    assert_eq!(text(&unnamed), describe(&unnamed, language), "{reason}");
                    let refused = unnamed.with_param("provider", name);
                    let told = text(&refused.clone().with_param("goalTitle", "Ship it"));
                    assert!(told.title.contains(name), "{language}: {told:?}");
                    let is_lead = reason == "crew_lead";
                    assert_eq!(
                        told.hint.contains("Ship it"),
                        is_lead,
                        "{language}: {told:?}"
                    );
                    said.extend([told, text(&refused)]);
                }
                for (at, told) in said.iter().enumerate() {
                    let all = format!("{}{}", told.title, told.hint);
                    assert!(!all.contains(['{', '}']), "{language}: {told:?}");
                    assert!(!all.contains("providers."), "{language}: {told:?}");
                    let twice = said[..at]
                        .iter()
                        .filter(|before| before.title == told.title);
                    assert_eq!(twice.count(), at % 2, "{language}: {told:?}");
                }
            }
        }
    }

    #[test]
    fn aligns_wide_characters() {
        let mut table = Table::new(vec!["帳號".into(), "STATUS".into()]);
        table.push(vec!["Work".into(), "執行中".into()]);
        table.push(vec!["工作用".into(), "ok".into()]);
        let rendered = anstream::adapter::strip_str(&table.render()).to_string();
        let lines: Vec<&str> = rendered.lines().collect();
        assert_eq!(lines[0], "帳號    STATUS");
        assert_eq!(lines[1], "Work    執行中");
        assert_eq!(lines[2], "工作用  ok");
    }
}
