//! The accounts overview as one phone's session serves it: the overview and one account's
//! detail read for the request, stopping an account (checked against the phone's switches as
//! they stand and recorded), and the overview's stream while the phone watches it. The stream
//! reads the overview again at most once a second, however much changes meanwhile, and sends
//! only the accounts that differ from what it sent; it ends with `accounts.unwatch`, with the
//! switch to view, or with the session.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use cm_remote::api::{
    AccountsEvent, AccountsOverview, ApiError, ApiResponse, GetAccountDetail, Method, StopAccount,
    limits,
};
use tokio::sync::{broadcast, mpsc};
use tokio::task::AbortHandle;

use super::Shared;
use super::deferred::audited;
use super::errors::to_phone;
use super::gate::{self, Action};
use super::session::{Session, allowed_now};
use super::whose::Ears;
use super::work::{Job, Work};
use crate::remote::secrets::PhoneId;
use crate::remote::service::{Answer, Wake};

/// The language the computer's own sentences take, before the phone said one.
const FALLBACK_LANGUAGE: &str = "en";

/// The overview's stream for one session.
pub(crate) struct AccountsFeed {
    receiver: mpsc::UnboundedReceiver<AccountsEvent>,
    task: AbortHandle,
}

impl AccountsFeed {
    /// Follows from the moment `accounts.watch` is answered: whatever changes after that wakes
    /// the stream, and its first reading goes out whole, so that nothing a phone's
    /// `accounts.overview` read before or after it missed is left out.
    fn start(
        shared: &Arc<Shared>,
        phone: PhoneId,
        ears: Ears,
        work: &mut Work,
        wake: Wake,
    ) -> Self {
        let (sender, receiver) = mpsc::unbounded_channel();
        let accounts = Arc::clone(&shared.accounts);
        let changes = accounts.changes();
        let shared = Arc::clone(shared);
        let language = move || language_of(&shared, phone);
        let heard = move |overview| ears.overview(overview);
        let task = work.spawn(follow(accounts, changes, language, heard, sender, wake));
        Self { receiver, task }
    }

    pub(super) fn take(&mut self) -> Vec<AccountsEvent> {
        let mut events = Vec::new();
        while let Ok(event) = self.receiver.try_recv() {
            events.push(event);
        }
        events
    }

    pub(super) fn stop(self) {
        self.task.abort();
    }
}

fn interval() -> Duration {
    limits::ACCOUNT_EVENT_INTERVAL
}

/// The stream: once something changed, wait the interval for whatever else does, read the
/// overview once and send what differs from the last reading sent, as the phone hears of each
/// (`heard`); the first, all of it.
async fn follow(
    accounts: Arc<dyn crate::remote::accounts::Accounts>,
    mut changes: broadcast::Receiver<()>,
    language: impl Fn() -> String + Send,
    heard: impl Fn(AccountsOverview) -> AccountsOverview + Send,
    sender: mpsc::UnboundedSender<AccountsEvent>,
    wake: Wake,
) {
    let mut last: Option<AccountsOverview> = None;
    loop {
        match changes.recv().await {
            Ok(()) | Err(broadcast::error::RecvError::Lagged(_)) => {}
            Err(broadcast::error::RecvError::Closed) => return,
        }
        // Whatever else changes within the interval goes in the same reading.
        tokio::time::sleep(interval()).await;
        while changes.try_recv().is_ok() {}
        let Ok(now) = accounts.overview(&language()).await else {
            continue;
        };
        let now = heard(now);
        let events = changed(last.as_ref(), &now);
        last = Some(now);
        if events.is_empty() {
            continue;
        }
        for event in events {
            if sender.send(event).is_err() {
                return;
            }
        }
        wake.wake();
    }
}

/// The events that take a phone from `before` to `after`: each account that differs, whole,
/// each that went, and the computer when it changed.
fn changed(before: Option<&AccountsOverview>, after: &AccountsOverview) -> Vec<AccountsEvent> {
    let mut events = Vec::new();
    if before.is_none_or(|before| before.computer != after.computer) {
        events.push(AccountsEvent::Computer {
            computer: after.computer.clone(),
        });
    }
    let earlier: HashMap<_, _> = before
        .map(|before| {
            before
                .accounts
                .iter()
                .map(|account| (account.id, account))
                .collect()
        })
        .unwrap_or_default();
    for account in &after.accounts {
        if earlier.get(&account.id) != Some(&account) {
            events.push(AccountsEvent::Changed {
                account: Box::new(account.clone()),
            });
        }
    }
    for id in earlier.keys() {
        if after.accounts.iter().all(|account| account.id != *id) {
            events.push(AccountsEvent::Removed { account: *id });
        }
    }
    events
}

fn language_of(shared: &Shared, phone: PhoneId) -> String {
    shared
        .notes
        .prefs(phone)
        .map_or_else(|| FALLBACK_LANGUAGE.to_owned(), |prefs| prefs.language)
}

impl Session {
    pub(super) fn serve_overview(&mut self) -> Result<AccountsOverview, ApiError> {
        let accounts = Arc::clone(&self.shared.accounts);
        let language = language_of(&self.shared, self.phone);
        let allowed = Arc::clone(&self.allowed);
        let ears = self.ears();
        self.later(Job::Free(Box::pin(async move {
            gate::still_allowed(&allowed_now(&allowed), Method::AccountsOverview)?;
            let overview = accounts
                .overview(&language)
                .await
                .map_err(|error| to_phone(&error))?;
            let overview = ears.overview(overview);
            Ok(Answer::ready(ApiResponse::AccountsOverview(overview)))
        })))
    }

    pub(super) fn serve_watch(&mut self) -> Result<(), ApiError> {
        gate::still_allowed(&allowed_now(&self.allowed), Method::WatchAccounts)?;
        if self.accounts_feed.is_none() {
            self.accounts_feed = Some(AccountsFeed::start(
                &self.shared,
                self.phone,
                self.ears(),
                &mut self.work,
                self.wake.clone(),
            ));
        }
        Ok(())
    }

    pub(super) fn serve_unwatch(&mut self) {
        if let Some(feed) = self.accounts_feed.take() {
            feed.stop();
        }
    }

    pub(super) fn serve_detail(
        &mut self,
        request: GetAccountDetail,
    ) -> Result<cm_remote::api::AccountDetail, ApiError> {
        let ears = self.ears();
        ears.check(request.account)?;
        let accounts = Arc::clone(&self.shared.accounts);
        let language = language_of(&self.shared, self.phone);
        let allowed = Arc::clone(&self.allowed);
        self.later(Job::Free(Box::pin(async move {
            gate::still_allowed(&allowed_now(&allowed), Method::AccountDetail)?;
            let detail = accounts
                .detail(request.account, &language)
                .await
                .map_err(|error| to_phone(&error))?;
            Ok(Answer::ready(ApiResponse::AccountDetail(
                ears.detail(detail)?,
            )))
        })))
    }

    /// The switches are checked again as they stand when the stop runs: one taken away since
    /// the request came refuses it.
    pub(super) fn serve_stop(
        &mut self,
        request: StopAccount,
    ) -> Result<cm_remote::api::AccountStop, ApiError> {
        let ears = self.ears();
        ears.check(request.account)?;
        let accounts = Arc::clone(&self.shared.accounts);
        let language = language_of(&self.shared, self.phone);
        let allowed = Arc::clone(&self.allowed);
        let (keep, phone) = (self.keep.clone(), self.phone);
        let StopAccount { account, seen, key } = request;
        let work = async move {
            let stopped = match gate::still_allowed(&allowed_now(&allowed), Method::StopAccount) {
                Ok(()) => accounts
                    .stop(account, seen, &language)
                    .await
                    .map_err(|error| to_phone(&error)),
                Err(refusal) => Err(refusal),
            };
            // Nothing stopped when the phone saw other numbers: the log says so.
            let logged = match &stopped {
                Ok(cm_remote::api::AccountStop::Changed { .. }) => Err(ApiError::Invalid {
                    field: "seen".to_owned(),
                }),
                Ok(_) => Ok(()),
                Err(error) => Err(error.clone()),
            };
            let _ = audited(
                &keep,
                phone,
                Action::StopAccount,
                Some(account),
                None,
                logged,
            )
            .await;
            stopped
        };
        let shared = Arc::clone(&self.shared);
        self.later(Job::Ordered(Box::pin(async move {
            // Sent again with its key, the first answer: nothing is stopped or recorded twice.
            let stopped = match key {
                Some(key) => {
                    let key = (phone, account, key);
                    shared.answers.stopped.answer(key, work).await
                }
                None => work.await,
            };
            Ok(Answer::ready(ApiResponse::StopAccount(
                ears.stop(stopped?)?,
            )))
        })))
    }

    /// The overview's events to send now; none once the dispatcher closed the stream.
    pub(super) fn take_accounts_events(&mut self, is_watching: bool) -> Vec<AccountsEvent> {
        if !is_watching {
            self.serve_unwatch();
            return Vec::new();
        }
        self.accounts_feed
            .as_mut()
            .map(AccountsFeed::take)
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use cm_remote::api::{
        AccountQuota, AccountRun, AccountState, AccountSummary, ComputerPlatform, ComputerSummary,
    };

    use super::*;

    fn account(name: &str) -> AccountSummary {
        AccountSummary {
            id: cm_chat_proto::InstanceId::from(uuid::Uuid::new_v4()),
            name: name.to_owned(),
            color_index: 0,
            run: AccountRun {
                state: AccountState::Stopped,
                since: "2026-11-21T08:00:00Z".parse().unwrap(),
                step: None,
                error: None,
                needs_computer: None,
            },
            quota: AccountQuota::default(),
            work: None,
            identity: None,
            seat: None,
            proxy: None,
            start_blocked: None,
            avatar: None,
            chat_start_blocked: None,
            has_claude: true,
            codex: None,
        }
    }

    fn overview(accounts: Vec<AccountSummary>) -> AccountsOverview {
        AccountsOverview {
            computer: ComputerSummary {
                name: "Studio".to_owned(),
                platform: ComputerPlatform::Mac,
                app_version: "0.1.42".to_owned(),
                is_keeping_awake: false,
            },
            accounts,
        }
    }

    /// An overview a test changes, telling the stream when it does.
    struct Changing {
        now: std::sync::Mutex<AccountsOverview>,
        changes: broadcast::Sender<()>,
    }

    #[async_trait::async_trait]
    impl crate::remote::accounts::Accounts for Changing {
        async fn overview(&self, _language: &str) -> Result<AccountsOverview, cm_proto::ApiError> {
            Ok(self.now.lock().unwrap().clone())
        }

        async fn detail(
            &self,
            _account: cm_chat_proto::InstanceId,
            _language: &str,
        ) -> Result<cm_remote::api::AccountDetail, cm_proto::ApiError> {
            Err(cm_proto::ApiError::not_found("account", "?"))
        }

        async fn stop(
            &self,
            _account: cm_chat_proto::InstanceId,
            _seen: cm_remote::api::StopSeen,
            _language: &str,
        ) -> Result<cm_remote::api::AccountStop, cm_proto::ApiError> {
            Err(cm_proto::ApiError::not_found("account", "?"))
        }

        fn changes(&self) -> broadcast::Receiver<()> {
            self.changes.subscribe()
        }

        fn alerts(&self) -> broadcast::Receiver<crate::remote::accounts::QuotaAlert> {
            broadcast::channel(1).1
        }
    }

    /// `accounts.watch` is answered before the phone reads `accounts.overview`, and the stream's
    /// first reading may come after a change the phone's reading missed: the first goes out
    /// whole, so the phone ends up where the computer is.
    #[tokio::test(start_paused = true)]
    async fn the_first_reading_after_watching_goes_out_whole() {
        let (work, demo) = (account("Work"), account("Demo"));
        let changing = Arc::new(Changing {
            now: std::sync::Mutex::new(overview(vec![work.clone(), demo.clone()])),
            changes: broadcast::channel(8).0,
        });
        let changes = changing.changes.subscribe();
        let (sender, mut received) = mpsc::unbounded_channel();
        let wake = Wake(Arc::new(tokio::sync::Notify::new()));
        let task = tokio::spawn(follow(
            Arc::clone(&changing) as Arc<dyn crate::remote::accounts::Accounts>,
            changes,
            || "en".to_owned(),
            |overview| overview,
            sender,
            wake,
        ));
        // The phone read the overview before Work started; the stream wakes once it did.
        let mut running = work.clone();
        running.run.state = AccountState::Running;
        *changing.now.lock().unwrap() = overview(vec![running.clone(), demo.clone()]);
        changing.changes.send(()).unwrap();
        tokio::time::sleep(interval() * 2).await;
        let mut events = Vec::new();
        while let Ok(event) = received.try_recv() {
            events.push(event);
        }
        assert_eq!(
            events.len(),
            3,
            "the computer and both accounts: {events:?}"
        );
        assert!(events.contains(&AccountsEvent::Changed {
            account: Box::new(running)
        }));
        assert!(events.contains(&AccountsEvent::Changed {
            account: Box::new(demo)
        }));
        // From then on only what differs.
        changing.changes.send(()).unwrap();
        tokio::time::sleep(interval() * 2).await;
        assert!(received.try_recv().is_err(), "nothing changed since");
        task.abort();
    }

    #[test]
    fn only_what_differs_goes_out() {
        let (work, demo) = (account("Work"), account("Demo"));
        let before = overview(vec![work.clone(), demo.clone()]);
        assert!(changed(Some(&before), &before).is_empty());
        let mut running = work.clone();
        running.run.state = AccountState::Running;
        let mut after = overview(vec![running.clone()]);
        after.computer.is_keeping_awake = true;
        let events = changed(Some(&before), &after);
        assert_eq!(
            events,
            [
                AccountsEvent::Computer {
                    computer: after.computer.clone()
                },
                AccountsEvent::Changed {
                    account: Box::new(running)
                },
                AccountsEvent::Removed { account: demo.id },
            ]
        );
        assert_eq!(
            changed(None, &before).len(),
            3,
            "everything, without a start"
        );
    }
}
