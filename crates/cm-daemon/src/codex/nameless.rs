//! What leaves the person's own screens of an account's Codex: plugins and problem reports learn
//! whether somebody is signed in, and nothing that is that person's.

use cm_proto::{CodexSetup, CodexSignIn, CodexStatus, ErrorCode};

/// Takes out who is signed in and on which plan, a sign-in under way, whose code and page would
/// let somebody else in, and Codex's own words, which can quote the person's settings.
pub(crate) fn make_nameless(status: &mut CodexStatus) {
    status.signing_in = None;
    match &mut status.sign_in {
        CodexSignIn::SignedIn { email, plan, .. } => (*email, *plan) = (None, None),
        CodexSignIn::Ended { email } => *email = None,
        CodexSignIn::Unread
        | CodexSignIn::SignedOut
        | CodexSignIn::LeftBehind
        | CodexSignIn::Unknown => {}
    }
    if let CodexSetup::Failed { error } = &mut status.setup
        && error.code != ErrorCode::CodexNotInstalled
    {
        error.params.retain(|name, _| name == "account");
    }
}

#[cfg(test)]
mod tests {
    use cm_proto::{ApiError, CodexSignInStep, CodexSignInWay, CodexSigningIn};
    use jiff::Timestamp;

    use super::*;

    fn failed(code: ErrorCode, key: &str, words: &str) -> CodexSetup {
        let error = ApiError::new(code, "Codex cannot be used").with_param("account", "Work");
        CodexSetup::Failed {
            error: error.with_param(key, words),
        }
    }

    #[test]
    fn only_that_somebody_is_signed_in_is_left() {
        let email = || Some("SECRET@example.com".to_owned());
        let signed_in = |email, plan| CodexSignIn::SignedIn {
            email,
            plan,
            is_key: false,
        };
        let waiting = CodexSignInStep::Waiting {
            user_code: Some("SECRET-CODE".into()),
            page: Some("https://example.com/SECRET".into()),
        };
        for (sign_in, left) in [
            (signed_in(email(), email()), signed_in(None, None)),
            (
                CodexSignIn::Ended { email: email() },
                CodexSignIn::Ended { email: None },
            ),
            (CodexSignIn::SignedOut, CodexSignIn::SignedOut),
        ] {
            let mut status = CodexStatus {
                setup: failed(ErrorCode::CodexSettingsBroken, "reason", "key = SECRET"),
                version: Some("0.180.0".into()),
                sign_in,
                signing_in: Some(CodexSigningIn {
                    way: CodexSignInWay::DeviceCode,
                    step: waiting.clone(),
                    started_at: Timestamp::UNIX_EPOCH,
                }),
            };
            make_nameless(&mut status);
            assert_eq!(status.sign_in, left);
            assert_eq!(status.version.as_deref(), Some("0.180.0"));
            let text = serde_json::to_string(&status).unwrap();
            assert!(!text.contains("SECRET"), "{text}");
            assert!(text.contains("codex_settings_broken"), "{text}");
            assert!(text.contains("Work"), "{text}");
        }
    }

    /// Those are our own scripts' words, and what is wrong is told by nothing else.
    #[test]
    fn why_it_could_not_be_installed_stays() {
        let setup = failed(ErrorCode::CodexNotInstalled, "detail", "no room");
        let mut status = CodexStatus {
            setup: setup.clone(),
            ..super::super::unseen()
        };
        make_nameless(&mut status);
        assert_eq!(status.setup, setup);
    }
}
