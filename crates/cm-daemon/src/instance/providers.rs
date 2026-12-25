//! Which providers an account has, shared by its actor and its handles: a handle is held across
//! a change, and nobody may go by what the account had before.

use std::sync::Arc;

use cm_model::{Instance, Provider};
use tokio::sync::watch;

/// One bit for each provider.
#[derive(Debug, Clone, Default)]
pub(crate) struct SharedProviders(Arc<watch::Sender<u8>>);

impl SharedProviders {
    pub(crate) fn of(instance: &Instance) -> Self {
        let providers = Self::default();
        providers.follow(instance);
        providers
    }

    pub(crate) fn follow(&self, instance: &Instance) {
        let has = Provider::ALL
            .into_iter()
            .filter(|provider| instance.has(*provider))
            .fold(0, |has, provider| has | bit(provider));
        self.0.send_replace(has);
    }

    pub(crate) fn has(&self, provider: Provider) -> bool {
        is_in(*self.0.borrow(), provider)
    }

    /// Returns once the account has `provider`, or no longer, as `has` says.
    pub(crate) async fn until(&self, provider: Provider, has: bool) {
        let mut providers = self.0.subscribe();
        let _ = providers
            .wait_for(|providers| is_in(*providers, provider) == has)
            .await;
    }
}

fn bit(provider: Provider) -> u8 {
    1 << provider as u8
}

fn is_in(providers: u8, provider: Provider) -> bool {
    providers & bit(provider) != 0
}

#[cfg(all(test, feature = "fake", unix))]
mod tests {
    use futures::FutureExt;

    use super::*;
    use crate::instance::fixtures;

    #[tokio::test]
    async fn whoever_holds_it_hears_of_a_change() {
        let mut instance = fixtures::instance();
        let actors = SharedProviders::of(&instance);
        let handles = actors.clone();
        for (has_claude, has_codex) in [(true, false), (true, true), (false, true)] {
            (instance.has_claude, instance.has_codex) = (has_claude, has_codex);
            actors.follow(&instance);
            let has = Provider::ALL.map(|provider| handles.has(provider));
            assert_eq!(has, Provider::ALL.map(|provider| instance.has(provider)));
        }
    }

    #[tokio::test]
    async fn a_change_can_be_waited_for() {
        let mut instance = fixtures::instance();
        instance.has_codex = true;
        let providers = SharedProviders::of(&instance);
        providers.until(Provider::Claude, true).await;
        let mut gone = Box::pin(providers.until(Provider::Claude, false));
        assert!((&mut gone).now_or_never().is_none());
        instance.has_claude = false;
        providers.follow(&instance);
        gone.await;
    }
}
