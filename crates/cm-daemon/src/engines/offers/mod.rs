//! What the app asks once somebody signed in to an account's Claude Desktop (`docs/engines.md`
//! 〈登入後的提示〉): whether the account's conversations may use that sign-in too. Asking is all
//! this does: a person's click starts `engine.authorize`, and what Claude Desktop keeps of its
//! sign-in is never looked at.
//!
//! Claude Desktop tells nobody that it was signed in to. Two things say so, and whichever comes
//! first is asked about:
//! - the official page returned to it (`crate::guest_browser`): somebody came back from there, and
//!   nobody knows who;
//! - it gives Claude Code another address than before, known once its Code tab is used.
//!
//! A sign-in is asked about once, until somebody answers, over the daemon's restarts too. An
//! account the person put off is never asked about by itself again.

mod account;
mod follow;
mod settle;

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use cm_model::{ClaudeEngineSetting, InstanceId, Provider};
use cm_proto::{ApiError, EngineOffer, EngineOfferChanged, Event};

use self::account::{Account, UNKNOWN, askable, normalized};
pub(crate) use self::follow::follow;
use self::settle::{askable_now, settle};
use crate::daemon::Daemon;
use crate::events::EventBus;
use crate::instance::InstanceHandle;
use crate::store_handle::StoreHandle;

pub(crate) struct Offers {
    store: StoreHandle,
    events: EventBus,
    accounts: Mutex<HashMap<InstanceId, Account>>,
    /// One saves at a time, so that the last one saves the latest.
    saving: tokio::sync::Mutex<()>,
}

impl Offers {
    /// With what an earlier daemon asked and what was put off.
    pub(crate) async fn load(store: &StoreHandle, events: EventBus) -> Arc<Self> {
        let kept = store
            .call(|store| Ok((store.engine_offers()?, store.company_managed()?)))
            .await;
        let (kept, managed) = kept.unwrap_or_else(|error| {
            tracing::warn!(code = %error.code, "what was asked about Claude Desktop's sign-ins could not be read");
            Default::default()
        });
        let accounts = kept
            .into_iter()
            .map(|(instance, mut records)| {
                // The company's since then: not for the person to decide.
                if managed.contains(&instance) {
                    records.retain(|record| record.is_declined);
                }
                (instance, Account::kept(instance, records))
            })
            .collect();
        Arc::new(Self {
            store: store.clone(),
            events,
            accounts: Mutex::new(accounts),
            saving: tokio::sync::Mutex::default(),
        })
    }

    /// Everything that waits for an answer.
    pub(crate) fn views(&self) -> Vec<EngineOffer> {
        self.lock()
            .values()
            .filter_map(|account| account.asked.clone())
            .collect()
    }

    /// Not now, for the question that named `email`, or nobody. Saved even if it changes nothing:
    /// the first try may have failed at just that.
    pub(crate) async fn decline(
        &self,
        instance: InstanceId,
        email: Option<&str>,
    ) -> Result<(), ApiError> {
        self.change(instance, |account| account.decline(email.map(normalized)));
        self.save(instance).await
    }

    /// Changes the account's by `change`, and tells clients where another question or none waits
    /// for an answer after it. Whether there is something new to keep.
    fn change(&self, instance: InstanceId, change: impl FnOnce(&mut Account)) -> bool {
        let mut accounts = self.lock();
        let account = accounts.entry(instance).or_default();
        let (asked, declined) = (account.asked.clone(), account.declined.clone());
        change(account);
        let is_told = account.asked != asked;
        if is_told {
            let offer = account.asked.clone();
            let is_named = offer.as_ref().is_some_and(|offer| offer.email.is_some());
            tracing::info!(%instance, is_asked = offer.is_some(), is_named, "what is asked about Claude Desktop's sign-in changed");
            // Under the lock: clients hear of it in the order it happened.
            self.events
                .publish(Event::EngineOffer(EngineOfferChanged { instance, offer }));
        }
        is_told || account.declined != declined
    }

    async fn save(&self, instance: InstanceId) -> Result<(), ApiError> {
        let _turn = self.saving.lock().await;
        let Some(records) = self.lock().get(&instance).map(Account::records) else {
            return Ok(());
        };
        self.store
            .call(move |store| store.save_engine_offers(instance, &records))
            .await
    }

    async fn keep(&self, instance: InstanceId) {
        if let Err(error) = self.save(instance).await {
            tracing::warn!(%instance, code = %error.code, "what is asked about Claude Desktop's sign-in could not be kept");
        }
    }

    /// Looks at the account as it stands now, which conversations use as `setting` says. Whether
    /// there is something new to keep.
    fn look(
        &self,
        daemon: &Arc<Daemon>,
        instance: InstanceId,
        handle: &InstanceHandle,
        setting: ClaudeEngineSetting,
    ) -> bool {
        if !handle.has(Provider::Claude) {
            return self.change(instance, |account| {
                account.stop_settling();
                account.asked = None;
            });
        }
        // Not as an event says it was: an old one would make news of who signed in long ago.
        let status = handle.status();
        let Some(engines) = status.engines.as_deref() else {
            return false;
        };
        self.change(instance, |account| {
            let news = account.look(engines, |about| askable(instance, &status, setting, about));
            if let Some(email) = news {
                settle(daemon, instance, account, Some(email));
            }
        })
    }

    /// The official page returned to the account's Claude Desktop. Whether there is something new
    /// to keep.
    fn returned(&self, daemon: &Arc<Daemon>, instance: InstanceId) -> bool {
        let is_askable = askable_now(daemon, instance, &UNKNOWN).is_some();
        self.change(instance, |account| {
            if account.returned(is_askable) {
                settle(daemon, instance, account, UNKNOWN);
            }
        })
    }

    /// The account goes away; what was kept goes with it.
    fn forget(&self, instance: InstanceId) {
        if let Some(mut account) = self.lock().remove(&instance) {
            account.stop_settling();
        }
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<InstanceId, Account>> {
        self.accounts.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
