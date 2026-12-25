//! What is known of one account's Codex: how far its installation is, as its Linux says, whether
//! its service starts, what it showed last, and a sign-in under way.

use std::sync::Arc;

use cm_instance::CodexInstall;
use cm_proto::{
    ApiError, CodexSetup, CodexSignIn, CodexSignInStep, CodexSigningIn, CodexStatus, ErrorCode,
};
use jiff::Timestamp;

use super::look::Found;
use super::seen::{KeptModels, Seen};
use crate::runtime::real::mapping;

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Known {
    setup: CodexSetup,
    /// Why its service was last found not to start, though Codex is installed.
    trouble: Option<ApiError>,
    pub(super) seen: Seen,
    pub(super) signing_in: Option<CodexSigningIn>,
}

impl Default for Known {
    fn default() -> Self {
        Self::as_seen(Seen::default())
    }
}

impl Known {
    /// Before its Linux says anything.
    pub(super) fn as_seen(seen: Seen) -> Self {
        Self {
            setup: CodexSetup::Waiting,
            trouble: None,
            seen,
            signing_in: None,
        }
    }

    pub(super) fn status(&self) -> CodexStatus {
        let setup = match (&self.setup, &self.trouble) {
            (CodexSetup::Ready, Some(error)) => CodexSetup::Failed {
                error: error.clone(),
            },
            // Nothing looks at it while Linux is off: what was there still is.
            (CodexSetup::Waiting, _) if self.seen.version.is_some() => CodexSetup::Ready,
            (setup, _) => setup.clone(),
        };
        CodexStatus {
            setup,
            version: self.seen.version.clone(),
            sign_in: self.seen.sign_in.clone(),
            signing_in: self.signing_in.clone(),
        }
    }

    pub(super) fn take_install(&mut self, install: &CodexInstall, command: &str) {
        self.setup = mapping::codex_setup(install, command);
        match install {
            CodexInstall::Ready { version } => self.seen.version = Some(version.clone()),
            // Linux stopped, and the service that had failed with it.
            CodexInstall::Waiting => self.trouble = None,
            CodexInstall::Installing { .. } | CodexInstall::Failed { .. } => {}
        }
    }

    /// Whether its service starts, as `ready` found. Any other failure says nothing of it.
    pub(super) fn take_ready(&mut self, result: &Result<(), ApiError>) {
        match result {
            Ok(()) => self.trouble = None,
            Err(error)
                if matches!(
                    error.code,
                    ErrorCode::CodexSettingsBroken | ErrorCode::CodexServerFailed
                ) =>
            {
                self.trouble = Some(error.clone());
            }
            Err(_) => {}
        }
    }

    /// Takes in a look at it. What could not be told now stays as it was.
    pub(super) fn take_found(&mut self, found: Found, at: Timestamp) {
        if let Some(sign_in) = found.sign_in {
            self.take_sign_in(sign_in);
        }
        if let Some(limits) = &found.limits {
            self.seen.quota = Some(limits.quota(at));
        }
        if let Some(models) = found.models {
            self.seen.models = Some(Arc::new(KeptModels {
                models: models.models,
                default_model: models.default_model,
                default_efforts: models.default_efforts,
                read_at: Some(at),
            }));
        }
    }

    /// The quota goes with whoever it was; that of a sign-in that ended is still theirs.
    pub(super) fn take_sign_in(&mut self, now: CodexSignIn) {
        let before = email(&self.seen.sign_in);
        let now = match now {
            // Codex does not say any more who it was.
            CodexSignIn::Ended { email: None } => CodexSignIn::Ended {
                email: before.clone(),
            },
            // Nor that there was somebody, whose sign-in no copy of the account has.
            CodexSignIn::SignedOut if self.seen.sign_in == CodexSignIn::LeftBehind => {
                CodexSignIn::LeftBehind
            }
            now => now,
        };
        let is_theirs = match &now {
            CodexSignIn::Ended { .. } => true,
            CodexSignIn::SignedIn { email, is_key, .. } => !is_key && *email == before,
            _ => false,
        };
        if !is_theirs {
            self.seen.quota = None;
        }
        // Somebody signed in after all, as in a terminal: that it failed before is over.
        if matches!(now, CodexSignIn::SignedIn { .. }) && now != self.seen.sign_in {
            self.signing_in
                .take_if(|signing_in| matches!(signing_in.step, CodexSignInStep::Failed { .. }));
        }
        self.seen.sign_in = now;
    }
}

fn email(sign_in: &CodexSignIn) -> Option<String> {
    match sign_in {
        CodexSignIn::SignedIn { email, .. } | CodexSignIn::Ended { email } => email.clone(),
        CodexSignIn::Unread
        | CodexSignIn::SignedOut
        | CodexSignIn::LeftBehind
        | CodexSignIn::Unknown => None,
    }
}

#[cfg(test)]
mod tests {
    use cm_proto::CodexSignInWay;
    use serde_json::json;

    use super::super::reading::{Limits, Models};
    use super::super::unseen;
    use super::*;

    const VERSION: &str = "0.180.0";

    fn ready() -> CodexInstall {
        CodexInstall::Ready {
            version: VERSION.into(),
        }
    }

    fn refused(code: ErrorCode) -> Result<(), ApiError> {
        Err(ApiError::new(code, "refused"))
    }

    #[test]
    fn an_installed_one_stays_so_while_linux_is_off() {
        let mut known = Known::default();
        assert_eq!(known.status(), unseen());
        let percent = Some(40);
        known.take_install(&CodexInstall::Installing { percent }, "claude1");
        let shown = known.status();
        assert_eq!(shown.setup, CodexSetup::Installing { percent });
        assert_eq!(shown.version, None);

        known.take_install(&ready(), "claude1");
        let installed = known.status();
        assert_eq!(installed.setup, CodexSetup::Ready);
        assert_eq!(installed.version.as_deref(), Some(VERSION));
        known.take_install(&CodexInstall::Waiting, "claude1");
        assert_eq!(known.status(), installed);
    }

    #[test]
    fn a_failed_installation_names_the_account_and_why() {
        let mut known = Known::default();
        let detail = "no network".into();
        known.take_install(&CodexInstall::Failed { detail }, "claude3");
        let CodexSetup::Failed { error } = known.status().setup else {
            panic!("expected a failure");
        };
        assert_eq!(error.code, ErrorCode::CodexNotInstalled);
        assert_eq!(error.param("account"), Some("claude3"));
        assert_eq!(error.param("detail"), Some("no network"));
        // The next start tries again.
        known.take_install(&CodexInstall::Waiting, "claude3");
        assert_eq!(known.status(), unseen());
    }

    #[test]
    fn a_service_that_does_not_start_shows_until_it_does_or_linux_stops() {
        for code in [ErrorCode::CodexSettingsBroken, ErrorCode::CodexServerFailed] {
            let mut known = Known::default();
            known.take_install(&ready(), "claude1");
            known.take_ready(&refused(code));
            let shown = known.status();
            assert!(matches!(&shown.setup, CodexSetup::Failed { error } if error.code == code));
            assert_eq!(shown.version.as_deref(), Some(VERSION), "it is installed");

            known.take_ready(&Ok(()));
            assert_eq!(known.status().setup, CodexSetup::Ready);
            known.take_ready(&refused(code));
            known.take_install(&CodexInstall::Waiting, "claude1");
            assert_eq!(known.status().setup, CodexSetup::Ready);
            known.take_install(&ready(), "claude1");
            assert_eq!(known.status().setup, CodexSetup::Ready);
        }
    }

    #[test]
    fn what_kept_somebody_from_waiting_for_it_says_nothing_of_the_service() {
        let mut known = Known::default();
        known.take_install(&ready(), "claude1");
        for code in [
            ErrorCode::InstanceNotRunning,
            ErrorCode::AccountCopyRestricted,
            ErrorCode::ProxyNotSet,
        ] {
            known.take_ready(&refused(code));
            assert_eq!(known.status().setup, CodexSetup::Ready);
        }
        known.take_ready(&refused(ErrorCode::CodexServerFailed));
        known.take_ready(&refused(ErrorCode::InstanceNotRunning));
        assert!(matches!(known.status().setup, CodexSetup::Failed { .. }));
    }

    fn signed_in(email: &str) -> CodexSignIn {
        CodexSignIn::SignedIn {
            email: Some(email.into()),
            plan: Some("plus".into()),
            is_key: false,
        }
    }

    fn limits(used: u32) -> Option<Limits> {
        let window = json!({ "usedPercent": used, "windowDurationMins": 300 });
        Limits::read(&json!({ "rateLimits": { "limitId": "codex", "primary": window } }))
    }

    /// The share used of the only window that is known.
    fn used(known: &Known) -> Option<u8> {
        Some(known.seen.quota.as_ref()?.windows.first()?.percent)
    }

    #[test]
    fn what_could_not_be_told_stays_as_it_was() {
        let mut known = Known::default();
        let whole = Found {
            sign_in: Some(signed_in("zoe@example.com")),
            limits: limits(44),
            models: Some(Models {
                default_model: Some("gpt-5.5".into()),
                ..Models::default()
            }),
        };
        known.take_found(whole, Timestamp::UNIX_EPOCH);
        assert_eq!(known.status().sign_in, signed_in("zoe@example.com"));
        assert_eq!(used(&known), Some(44));
        let models = known.seen.models.clone().unwrap();
        assert_eq!(models.default_model.as_deref(), Some("gpt-5.5"));
        assert_eq!(models.read_at, Some(Timestamp::UNIX_EPOCH));

        let before = known.clone();
        known.take_found(Found::default(), Timestamp::now());
        assert_eq!(known, before);
    }

    #[test]
    fn the_quota_goes_with_whoever_it_is_of() {
        let zoe = || signed_in("zoe@example.com");
        let ended = |email: Option<&str>| CodexSignIn::Ended {
            email: email.map(str::to_owned),
        };
        let key = CodexSignIn::SignedIn {
            email: None,
            plan: None,
            is_key: true,
        };
        for (now, shown, is_kept) in [
            (zoe(), zoe(), true),
            (ended(None), ended(Some("zoe@example.com")), true),
            (
                signed_in("ann@example.com"),
                signed_in("ann@example.com"),
                false,
            ),
            (key.clone(), key, false),
            (CodexSignIn::SignedOut, CodexSignIn::SignedOut, false),
        ] {
            let mut known = Known::default();
            known.take_sign_in(zoe());
            known.seen.quota = limits(44).map(|limits| limits.quota(Timestamp::UNIX_EPOCH));
            known.take_sign_in(now);
            assert_eq!(known.status().sign_in, shown);
            assert_eq!(used(&known), is_kept.then_some(44), "{shown:?}");
        }
    }

    #[test]
    fn a_sign_in_that_no_copy_has_is_asked_for_until_somebody_signs_in() {
        let mut known = Known::as_seen(Seen::left_behind());
        let copied = known.status();
        assert_eq!(copied.sign_in, CodexSignIn::LeftBehind);
        assert_eq!(copied.setup, CodexSetup::Waiting);
        // All that Codex says itself once it is there.
        known.take_install(&ready(), "claude1");
        known.take_sign_in(CodexSignIn::SignedOut);
        assert_eq!(known.status().sign_in, CodexSignIn::LeftBehind);
        for now in [signed_in("zoe@example.com"), CodexSignIn::SignedOut] {
            known.take_sign_in(now.clone());
            assert_eq!(known.status().sign_in, now);
        }
    }

    #[test]
    fn a_failure_shows_until_somebody_signs_in_some_other_way() {
        let failed = CodexSignInStep::Failed {
            error: ApiError::new(ErrorCode::LoginCallbackFailed, "no"),
        };
        let starting = CodexSignInStep::Starting {
            is_preparing_browser: false,
        };
        let zoe = || signed_in("zoe@example.com");
        for (step, before, now, is_kept) in [
            (
                &failed,
                CodexSignIn::SignedOut,
                CodexSignIn::SignedOut,
                true,
            ),
            (&failed, zoe(), zoe(), true),
            (&failed, CodexSignIn::SignedOut, zoe(), false),
            (&failed, zoe(), signed_in("ann@example.com"), false),
            // That one goes on, and says itself how it ends.
            (&starting, CodexSignIn::SignedOut, zoe(), true),
        ] {
            let mut known = Known::default();
            known.take_sign_in(before);
            known.signing_in = Some(CodexSigningIn {
                way: CodexSignInWay::Browser,
                step: step.clone(),
                started_at: Timestamp::UNIX_EPOCH,
            });
            known.take_sign_in(now.clone());
            assert_eq!(known.signing_in.is_some(), is_kept, "{step:?} {now:?}");
        }
    }

    #[test]
    fn the_same_person_back_after_it_ended_has_their_quota_still() {
        let mut known = Known::default();
        known.take_sign_in(signed_in("zoe@example.com"));
        known.seen.quota = limits(44).map(|limits| limits.quota(Timestamp::UNIX_EPOCH));
        known.take_sign_in(CodexSignIn::Ended { email: None });
        known.take_sign_in(signed_in("zoe@example.com"));
        assert_eq!(used(&known), Some(44));
    }
}
