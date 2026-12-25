//! Which addresses the sign-in flow accepts, and where their pages send the browser afterwards.

use std::net::Ipv4Addr;

use url::{Host, Url};

/// Sign-in pages live on these sites or their subdomains.
const SIGN_IN_SITES: &[&str] = &["claude.ai", "claude.com", "anthropic.com"];
/// Where OpenAI signs people in: this host alone.
const OPENAI_HOST: &str = "auth.openai.com";
pub(crate) const MAX_PAGE_LEN: usize = 4 * 1024;
/// Where a sign-in without a listener sends the browser: a page that shows the code to paste into
/// Claude Code.
const MANUAL_REDIRECT: &str = "https://platform.claude.com/oauth/code/callback";

/// An `https` page on a sign-in site, at most 4 KiB, without credentials or an unusual port.
pub(crate) fn is_sign_in_page(url: &Url) -> bool {
    is_plain_page(url) && matches!(url.host(), Some(Host::Domain(host)) if is_sign_in_site(host))
}

fn is_plain_page(url: &Url) -> bool {
    url.as_str().len() <= MAX_PAGE_LEN
        && url.scheme() == "https"
        && url.username().is_empty()
        && url.password().is_none()
        && url.port().is_none()
}

/// The page `claude auth login` asks for (`…/oauth/authorize`), naming `email` as the account it
/// is for when one is given, and no other.
pub(crate) fn is_authorization(url: &Url, email: Option<&str>) -> bool {
    let is_page = is_sign_in_page(url)
        && url.path().ends_with("/oauth/authorize")
        && url
            .path_segments()
            .is_some_and(|segments| segments.count() <= 3);
    let mut hints = url
        .query_pairs()
        .filter(|(name, _)| name == "login_hint")
        .map(|(_, value)| value.into_owned());
    let hint = hints.next();
    is_page
        && hints.next().is_none()
        && email.is_none_or(|email| {
            hint.is_some_and(|hint| hint.to_lowercase() == email.trim().to_lowercase())
        })
}

/// The page `codex login` asks for, which signs in to OpenAI. It is no sign-in page of Claude's
/// ([`is_sign_in_page`]), nor is any of those this.
pub(crate) fn is_openai_authorization(url: &Url) -> bool {
    is_plain_page(url)
        && url.host() == Some(Host::Domain(OPENAI_HOST))
        && url.path() == "/oauth/authorize"
}

fn is_sign_in_site(host: &str) -> bool {
    SIGN_IN_SITES.iter().any(|site| {
        host == *site
            || host
                .strip_suffix(site)
                .is_some_and(|prefix| prefix.ends_with('.') && prefix.len() > 1)
    })
}

/// Whether the page `url` sends the browser back to Claude Code's listener inside Linux, where
/// a sign-in finishes without anyone pasting a code.
pub(crate) fn has_listener_redirect(url: &str) -> bool {
    Url::parse(url).is_ok_and(|url| {
        url.query_pairs()
            .any(|(name, value)| name == "redirect_uri" && is_listener(&value))
    })
}

/// The port of that listener.
pub(crate) fn listener_port(url: &str) -> Option<u16> {
    let url = Url::parse(url).ok()?;
    url.query_pairs()
        .find(|(name, value)| name == "redirect_uri" && is_listener(value))
        .and_then(|(_, value)| Url::parse(&value).ok()?.port())
}

/// Whether the page `url` shows a code to paste into Claude Code ([`MANUAL_REDIRECT`]).
pub(crate) fn is_manual_sign_in(url: &str) -> bool {
    Url::parse(url).is_ok_and(|url| {
        url.query_pairs()
            .any(|(name, value)| name == "redirect_uri" && value == MANUAL_REDIRECT)
    })
}

/// `http://localhost:<port>/…` or `http://127.0.0.1:<port>/…`, where Claude Code waits for
/// the redirect.
fn is_listener(text: &str) -> bool {
    let Ok(url) = Url::parse(text) else {
        return false;
    };
    let is_loopback = match url.host() {
        Some(Host::Domain(host)) => host == "localhost",
        Some(Host::Ipv4(address)) => address == Ipv4Addr::LOCALHOST,
        _ => false,
    };
    url.scheme() == "http"
        && is_loopback
        && url.username().is_empty()
        && url.password().is_none()
        && url.port().is_some_and(|port| port != 0)
}

/// The host and path of a URL for logs: never its query, which carries codes and state.
pub(crate) fn redacted(url: &Url) -> String {
    format!("{}{}", url.host_str().unwrap_or(""), url.path())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(text: &str) -> bool {
        is_sign_in_page(&Url::parse(text).unwrap())
    }

    #[test]
    fn only_https_pages_on_the_sign_in_sites_open() {
        for text in [
            "https://claude.ai/oauth/authorize?code=true&state=x",
            "https://claude.com/cai/oauth/authorize?client_id=y",
            "https://console.anthropic.com/oauth/authorize",
            "https://CLAUDE.AI/login",
            "https://claude.ai:443/login",
        ] {
            assert!(page(text), "{text}");
        }
        for text in [
            "http://claude.ai/oauth",
            "https://claude.ai.evil.com/oauth",
            "https://evilclaude.ai/oauth",
            "https://notanthropic.com/",
            "https://.claude.ai/",
            "https://claude.ai:8443/oauth",
            "https://user:pw@claude.ai/oauth",
            "https://203.0.113.7/oauth",
            "https://[2001:db8::1]/oauth",
            "file:///etc/passwd",
            "javascript:alert(1)",
        ] {
            assert!(!page(text), "{text}");
        }
        let long = format!("https://claude.ai/?{}", "a".repeat(MAX_PAGE_LEN));
        assert!(!page(&long));
    }

    #[test]
    fn a_sign_in_for_an_account_opens_its_authorization_page_alone() {
        let is =
            |text: &str, email: Option<&str>| is_authorization(&Url::parse(text).unwrap(), email);
        let page = "https://claude.com/cai/oauth/authorize?code=true&state=s\
            &login_hint=desk%2Bx%40example.com";
        assert!(is(page, Some("Desk+x@example.com")));
        assert!(is(page, None));
        assert!(!is(page, Some("other@example.com")));
        assert!(is("https://claude.ai/oauth/authorize?state=s", None));
        assert!(!is(
            "https://claude.ai/oauth/authorize?state=s",
            Some("desk@example.com")
        ));
        assert!(!is(
            "https://claude.ai/oauth/authorize?login_hint=a%40b.c&login_hint=d%40e.f",
            Some("a@b.c")
        ));
        assert!(!is(
            "https://claude.ai/settings?login_hint=a%40b.c",
            Some("a@b.c")
        ));
        assert!(!is("https://example.com/oauth/authorize", None));
        assert!(!is("https://claude.ai/a/b/c/oauth/authorize", None));
    }

    #[test]
    fn only_openais_own_page_signs_in_to_codex() {
        let is = |text: &str| is_openai_authorization(&Url::parse(text).unwrap());
        for text in [
            "https://auth.openai.com/oauth/authorize?response_type=code&state=s\
                &redirect_uri=http%3A%2F%2F127.0.0.1%3A1455%2Fauth%2Fcallback",
            "https://AUTH.OpenAI.com:443/oauth/authorize",
        ] {
            assert!(is(text), "{text}");
            assert!(!page(text), "Claude's sign-in takes none of it: {text}");
        }
        for text in [
            "http://auth.openai.com/oauth/authorize",
            "https://auth.openai.com.example.com/oauth/authorize",
            "https://login.auth.openai.com/oauth/authorize",
            "https://openai.com/oauth/authorize",
            "https://xauth.openai.com/oauth/authorize",
            "https://auth-openai.com/oauth/authorize",
            "https://auth.openai.com./oauth/authorize",
            // A Cyrillic letter that looks like the first.
            "https://\u{430}uth.openai.com/oauth/authorize",
            "https://auth.openai.com:8443/oauth/authorize",
            "https://user:pw@auth.openai.com/oauth/authorize",
            "https://auth.openai.com@example.com/oauth/authorize",
            "https://example.com/https://auth.openai.com/oauth/authorize",
            "https://auth.openai.com/codex/device",
            "https://auth.openai.com/oauth/authorize/more",
            "https://auth.openai.com/",
            "https://claude.ai/oauth/authorize?state=s",
        ] {
            assert!(!is(text), "{text}");
        }
        let query = "a".repeat(MAX_PAGE_LEN);
        assert!(!is(&format!(
            "https://auth.openai.com/oauth/authorize?{query}"
        )));
    }

    #[test]
    fn a_page_that_returns_to_the_listener_is_told_apart() {
        for text in [
            "https://claude.ai/oauth/authorize?state=s&redirect_uri=http%3A%2F%2Flocalhost%3A54545%2Fcallback",
            "https://claude.ai/oauth/authorize?redirect_uri=http://localhost:54545/callback&state=s",
            "https://claude.ai/oauth/authorize?redirect_uri=http%3A//LOCALHOST:54545/&state=s",
            "https://claude.ai/oauth/authorize?redirect%5Furi=http%3A%2F%2F127.0.0.1%3A1%2F&state=s",
        ] {
            assert!(has_listener_redirect(text), "{text}");
            assert!(!is_manual_sign_in(text), "{text}");
        }
        for text in [
            "https://claude.ai/login",
            "https://claude.ai/oauth/authorize?code=true&state=s",
            "https://claude.ai/oauth/authorize?redirect_uri=https%3A%2F%2Flocalhost%3A54545%2Fcallback",
            "https://claude.ai/oauth/authorize?redirect_uri=http%3A%2F%2Fexample.com%3A54545%2Fcallback",
            "https://claude.ai/oauth/authorize?redirect_uri=http%3A%2F%2F%5B%3A%3A1%5D%3A54545%2F",
            "https://claude.ai/oauth/authorize?redirect_uri=http%3A%2F%2F198.51.100.2%3A54545%2F",
            "https://claude.ai/oauth/authorize?redirect_uri=http%3A%2F%2Flocalhost%2Fcallback",
            "https://claude.ai/oauth/authorize?redirect_uri=http%3A%2F%2Fu%3Ap%40localhost%3A1%2F",
            "https://claude.ai/oauth/authorize?redirect_uri=not+a+url",
            "https://claude.ai/oauth/authorize?redirect_uri",
            "https://claude.ai/oauth/authorize?xredirect_uri=http%3A%2F%2Flocalhost%3A1%2F",
            "not a page",
        ] {
            assert!(!has_listener_redirect(text), "{text}");
            assert!(!is_manual_sign_in(text), "{text}");
        }
        let manual = "https://claude.ai/oauth/authorize?state=s\
            &redirect_uri=https%3A%2F%2Fplatform.claude.com%2Foauth%2Fcode%2Fcallback";
        assert!(is_manual_sign_in(manual));
        assert!(!has_listener_redirect(manual));
        assert_eq!(listener_port(manual), None);
        let local = "https://claude.ai/oauth/authorize?state=s\
            &redirect_uri=http%3A%2F%2Flocalhost%3A54545%2Fcallback";
        assert_eq!(listener_port(local), Some(54545));
    }

    #[test]
    fn logs_never_see_the_query() {
        let url = Url::parse("https://claude.ai/oauth/authorize?code=secret&state=s").unwrap();
        assert_eq!(redacted(&url), "claude.ai/oauth/authorize");
        let url = Url::parse("https://auth.openai.com/oauth/authorize?state=secret").unwrap();
        assert_eq!(redacted(&url), "auth.openai.com/oauth/authorize");
    }
}
