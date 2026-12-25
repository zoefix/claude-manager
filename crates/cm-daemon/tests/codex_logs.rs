//! What Codex says when its service does not start can quote the person's own settings, and what
//! it says as somebody signs in would let another in: whoever asked is told, and no log line of
//! this workspace's crates has any of it. A file of its own, because the log subscriber is
//! process-wide.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use std::io::Write;
use std::sync::{Arc, Mutex, OnceLock};

use cm_daemon::testing::{self, CodexPerson};
use cm_proto::{CodexSetup, CodexSignInStep, CodexSignInWay, ErrorCode, InstanceTarget, method};
use common::codex::{Work, step};
use common::real::RealDaemon;

const SAID: &str = "config.toml:3:29: `experimental_bearer_token = \"TOKEN-SECRET` has no end";

/// Every line of this process, whichever test it comes from.
#[derive(Clone, Default)]
struct Captured(Arc<Mutex<Vec<u8>>>);

impl Captured {
    fn start() -> &'static Self {
        static LINES: OnceLock<Captured> = OnceLock::new();
        LINES.get_or_init(|| {
            let captured = Self::default();
            let writer = captured.clone();
            let subscriber = tracing_subscriber::fmt()
                .with_env_filter(
                    "cm_daemon=trace,cm_instance=trace,cm_guest=trace,cm_netstack=trace,cm_vm=trace",
                )
                .with_writer(move || writer.clone())
                .with_ansi(false)
                .finish();
            tracing::subscriber::set_global_default(subscriber).unwrap();
            captured
        })
    }

    fn text(&self) -> String {
        String::from_utf8_lossy(&self.0.lock().unwrap()).into_owned()
    }
}

impl Write for Captured {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[tokio::test]
async fn what_codex_says_of_the_settings_is_shown_and_never_logged() {
    let captured = Captured::start();
    let (daemon, client, account) = RealDaemon::with_ready_codex_account("Work").await;
    let data = daemon.daemon.paths.data_dir();
    for (code, key) in [
        (ErrorCode::CodexSettingsBroken, "reason"),
        (ErrorCode::CodexServerFailed, "detail"),
    ] {
        {
            let codex = &mut daemon.hypervisor.os.lock().unwrap().codex;
            let is_refused = code == ErrorCode::CodexSettingsBroken;
            codex.refused_settings = is_refused.then(|| SAID.to_owned());
            codex.service_failure = (!is_refused).then(|| SAID.to_owned());
        }
        let ready = testing::codex_ready(data, account).await.unwrap();
        let error = ready.unwrap_err();
        assert_eq!(error.code, code);
        assert_eq!(error.param(key), Some(SAID));
        common::eventually(|| async {
            let target = InstanceTarget {
                instance: account.to_string(),
            };
            let view = client.call::<method::InstanceGet>(target).await.unwrap();
            let setup = view.status.codex.unwrap().setup;
            setup
                == CodexSetup::Failed {
                    error: error.clone(),
                }
        })
        .await;
    }
    daemon.stop().await;

    let logs = captured.text();
    assert!(logs.contains("Codex is installed"), "{logs}");
    assert!(!logs.contains("TOKEN-SECRET"), "{logs}");
}

#[tokio::test]
async fn who_signs_in_and_what_lets_them_in_are_shown_and_never_logged() {
    let captured = Captured::start();
    let work = Work::new().await;
    let guest = work.guest();
    for way in [CodexSignInWay::Browser, CodexSignInWay::DeviceCode] {
        work.await_person(way).await;
        let words = "https://auth.example.com/token?code=SECRET-WORD refused SECRET-WORD";
        assert!(guest.fail_sign_in(words));
        work.until(|codex| matches!(step(codex), Some(CodexSignInStep::Failed { .. })))
            .await;
        work.await_person(way).await;
        assert!(guest.sign_in("secret.person@example.com"));
        work.until(|codex| codex.signing_in.is_none()).await;
    }
    guest.set_person(CodexPerson::Ended("secret.person@example.com".into()));
    work.ask::<method::CodexRefresh>().await.unwrap();
    work.ask::<method::CodexSignOut>().await.unwrap();
    work.remove_codex(true).await.unwrap();
    work.daemon.stop().await;

    let logs = captured.text();
    assert!(
        logs.contains("changed whether an account has Codex"),
        "{logs}"
    );
    for secret in [
        "secret.person",
        "SECRET-STATE",
        "SECRET-WORD",
        "SECR-CODE",
        "codex/device",
    ] {
        assert!(!logs.contains(secret), "{secret} in {logs}");
    }
}
