//! A simulated account's sign-ins of Claude Code (`docs/engines.md`), as a test says they are.

use cm_instance::{CliLogin, EnginePlace, PlaceSignIn, SignIns, SignedInPlace};
use cm_model::Instance;
use cm_proto::{ApiError, ClaudeEngine, ClaudeEngineStanding, ClaudeEngines};

use super::{FakeAccount, lock};
use crate::engines::SessionEngine;
use crate::engines::choice::{refusal, view};
use crate::runtime::{RuntimeUpdate, SessionRequest};

/// Stands in for the second place, for what a simulated session gets.
pub(super) const SECOND: &str = "/home/user/.claude-desktop";

impl FakeAccount {
    /// Says how the account is signed in from now on.
    pub(crate) fn set_sign_ins(&self, sign_ins: SignIns) {
        lock(&self.runtime.sign_ins).insert(self.id, sign_ins);
        let _ = self.read_engines();
    }

    fn sign_ins(&self) -> Option<SignIns> {
        self.settle();
        let mut sign_ins = lock(&self.runtime.sign_ins).get(&self.id).cloned()?;
        if let Some(expected) = self.runtime.unverified.expected(self.id) {
            sign_ins.withhold_own(&expected);
        }
        Some(sign_ins)
    }

    /// As a real account does, at once.
    fn settle(&self) {
        let Some(expected) = self.runtime.unverified.take_left(self.id) else {
            return;
        };
        let found = self.engine_signed_in(EnginePlace::Own);
        if found.is_signed_in
            && !found
                .email
                .is_some_and(|email| crate::engines::launch::is_same_email(&email, &expected))
        {
            self.engine_sign_out(EnginePlace::Own);
        }
        let (unverified, id) = (std::sync::Arc::clone(&self.runtime.unverified), self.id);
        tokio::spawn(async move { unverified.verified(id).await });
    }

    pub(crate) fn read_engines(&self) -> Result<ClaudeEngines, ApiError> {
        let engines = view(&self.sign_ins().unwrap_or_default());
        (self.report)(RuntimeUpdate::Engines(engines.clone()));
        Ok(engines)
    }

    pub(crate) fn engine_place(
        &self,
        engine: ClaudeEngine,
    ) -> Result<(EnginePlace, ClaudeEngines), ApiError> {
        let sign_ins = self.sign_ins().unwrap_or_default();
        let place = match engine {
            ClaudeEngine::Cli => EnginePlace::Own,
            ClaudeEngine::Desktop => sign_ins.engines().desktop_place,
        };
        Ok((place, view(&sign_ins)))
    }

    pub(crate) fn engine_signed_in(&self, place: EnginePlace) -> SignedInPlace {
        let sign_ins = lock(&self.runtime.sign_ins)
            .get(&self.id)
            .cloned()
            .unwrap_or_default();
        // A key or a token set for the whole Linux comes before any account, in both places.
        let has_key = sign_ins.cli.login == CliLogin::Configured;
        let found = match place {
            EnginePlace::Own => Some(sign_ins.cli),
            EnginePlace::Second => sign_ins.second,
        };
        let found =
            found.filter(|found| !has_key && found.login == CliLogin::Stored && !found.has_ended);
        SignedInPlace {
            is_signed_in: found.is_some(),
            email: found.and_then(|found| found.email),
            has_key,
        }
    }

    pub(crate) fn engine_sign_out(&self, place: EnginePlace) {
        if let Some(sign_ins) = lock(&self.runtime.sign_ins).get_mut(&self.id) {
            match place {
                EnginePlace::Own => sign_ins.cli = PlaceSignIn::default(),
                EnginePlace::Second => sign_ins.second = None,
            }
        }
    }

    /// As a real account decides it, where a test said how the account is signed in.
    pub(super) fn engine_env(
        &self,
        instance: &Instance,
        request: &SessionRequest,
    ) -> Result<Vec<(String, String)>, ApiError> {
        let SessionEngine::Conversation { choice, last, used } = &request.engine else {
            return Ok(Vec::new());
        };
        let Some(sign_ins) = self.sign_ins() else {
            used.set(choice.unwrap_or(ClaudeEngine::Cli), false);
            return Ok(Vec::new());
        };
        let engines = view(&sign_ins);
        let kept = last.map(|last| engines.goes_on_with(last));
        let engine = engines.resolve(choice.or(kept), instance.engine);
        let _ = self.read_engines();
        if let Some(error) = refusal(&engines, engine, &instance.command()) {
            return Err(error);
        }
        let is_second = engine == ClaudeEngine::Desktop
            && sign_ins.engines().desktop_place == EnginePlace::Second
            && engines.desktop.state == ClaudeEngineStanding::Ready;
        used.set(engine, is_second);
        Ok(if is_second {
            vec![("CLAUDE_CONFIG_DIR".to_owned(), SECOND.to_owned())]
        } else {
            Vec::new()
        })
    }
}
