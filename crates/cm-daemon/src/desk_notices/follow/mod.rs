//! What the notice window hears of, for as long as the daemon runs: each kind of news has a
//! task of its own that turns it into cards ([`super::stack`]).

mod accounts;
mod chats;
mod codex;
mod crew;
mod member;
mod moves;
#[cfg(test)]
mod testing;
mod workers;

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use cm_chat_proto::{ChatListEntry, ChatRef, InstanceId};
use cm_model::{Language, Provider};
use cm_proto::{
    ClaudeEngine, CrewGoal, CrewInbox, CrewProject, CrewTask, CrewThread, CrewWatchState, Event,
    TeamMemberRef,
};
use jiff::Timestamp;
use tokio::sync::broadcast::Receiver;
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;

use super::card::Card;
use super::news;
use crate::chat::Glance;
use crate::chat::limit_over::LimitOver;
use crate::daemon::Daemon;
use crate::handlers::preferences::record_quiet;
use crate::remote::accounts::{Accounts, AlertEvent, QuotaAlert};
use crate::remote::list::words::Language as ListLanguage;

/// The crew may take longer than this to say which conversations are its own.
const TOLD_WAIT: Duration = Duration::from_secs(30);

/// Follows everything from now on. Called before the accounts' usage is first looked at, whose
/// news is told only once.
pub(crate) fn follow(daemon: &Arc<Daemon>) {
    let window = &daemon.notice_window;
    let stop = || daemon.shutdown.clone();
    // Before anything has a card: without anyone signed in none is to show.
    if let Some(changes) = daemon.auth.watch_changes() {
        let follower = member::Follower::new(Arc::clone(window), daemon.auth.signed_in_user());
        tokio::spawn(follow_member(Arc::clone(daemon), follower, changes, stop()));
    }
    tokio::spawn(prefer(Arc::clone(daemon), stop()));
    tokio::spawn(keep(Arc::clone(daemon), stop()));
    tokio::spawn(watch_clock(Arc::clone(daemon), stop()));
    tokio::spawn(tell_news(
        Arc::clone(daemon),
        daemon.remote_accounts.alerts(),
        daemon.chat.subscribe_limits_over(),
        daemon.events.subscribe(),
        stop(),
    ));
    tokio::spawn(follow_accounts(
        Arc::clone(daemon),
        daemon.events.subscribe(),
        stop(),
    ));
    let of_chats = chats::Heard {
        chats: daemon.chat.subscribe(),
        cards: daemon.chat.subscribe_cards(),
        renamed: daemon.chat_titles.renamed(),
    };
    let of_crew = crew::Heard {
        events: daemon.events.subscribe(),
        answered: daemon.crew.answered().subscribe(),
        seen: daemon.chat.subscribe_hidden_seen(),
    };
    let (daemon, window, stop) = (Arc::clone(daemon), Arc::clone(window), stop());
    tokio::spawn(async move {
        // Until then a conversation of the crew's may look like one of the person's.
        while !daemon.chat.hidden.until_told(TOLD_WAIT).await {
            if stop.is_cancelled() {
                return;
            }
        }
        let source = Arc::new(OfDaemon(daemon));
        tokio::join!(
            chats::run(
                Arc::clone(&source),
                Arc::clone(&window),
                of_chats,
                stop.clone()
            ),
            crew::run(source, window, of_crew, stop),
        );
    });
}

/// The person's switches, and the language of the app.
async fn prefer(daemon: Arc<Daemon>, shutdown: CancellationToken) {
    let mut preferences = daemon.preferences.subscribe();
    loop {
        let notices = preferences.borrow_and_update().notices.clone();
        let language = daemon.language();
        daemon
            .notice_window
            .change(|stack, _| stack.follow(notices, language));
        tokio::select! {
            () = shutdown.cancelled() => return,
            changed = preferences.changed() => if changed.is_err() {
                return;
            },
        }
    }
}

/// Keeps what the person put away, one write after another.
async fn keep(daemon: Arc<Daemon>, shutdown: CancellationToken) {
    let window = &daemon.notice_window;
    match daemon.store.call(|store| store.notices_put_away()).await {
        Ok(Some(kept)) => window.change(|stack, _| stack.put_away.restore(&kept)),
        Ok(None) => {}
        Err(error) => {
            tracing::warn!(code = %error.code, "could not read which notices were put away");
        }
    }
    loop {
        tokio::select! {
            () = shutdown.cancelled() => return,
            () = window.is_put_away.notified() => {}
        }
        let Some(kept) = window.stack().put_away.take_changed() else {
            continue;
        };
        let written = daemon
            .store
            .call(move |store| store.keep_notices_put_away(&kept))
            .await;
        if let Err(error) = written {
            tracing::warn!(code = %error.code, "could not keep which notices were put away");
        }
    }
}

/// Lets time change what shows, and ends a quiet that is past.
async fn watch_clock(daemon: Arc<Daemon>, shutdown: CancellationToken) {
    let window = &daemon.notice_window;
    loop {
        tokio::select! {
            () = shutdown.cancelled() => return,
            () = window.pass_time() => {}
        }
        if let Some(past) = window.quiet_past(Timestamp::now())
            && let Err(error) = record_quiet(&daemon, None, Some(past)).await
        {
            tracing::warn!(code = %error.code, "could not end the notices' quiet");
        }
    }
}

async fn tell_news(
    daemon: Arc<Daemon>,
    mut alerts: Receiver<QuotaAlert>,
    mut limits_over: Receiver<LimitOver>,
    mut events: Receiver<Event>,
    shutdown: CancellationToken,
) {
    loop {
        let card = tokio::select! {
            () = shutdown.cancelled() => return,
            alert = alerts.recv() => match alert {
                Ok(alert) => Some(quota_card(&daemon, &alert).await),
                Err(RecvError::Lagged(_)) => None,
                Err(RecvError::Closed) => return,
            },
            over = limits_over.recv() => match over {
                Ok(over) => {
                    let title = daemon.chat_titles.title(&over.entry, list_language(&daemon));
                    Some(news::limit_over(&over, &title, Timestamp::now()))
                }
                Err(RecvError::Lagged(_)) => None,
                Err(RecvError::Closed) => return,
            },
            event = events.recv() => match event {
                Ok(Event::Notice(notice)) => news::notice(&notice, Timestamp::now()),
                Ok(Event::PluginNotified(said)) => Some(news::plugin(&said)),
                Ok(_) | Err(RecvError::Lagged(_)) => None,
                Err(RecvError::Closed) => return,
            },
        };
        if let Some(card) = card {
            daemon.notice_window.tell(card);
        }
    }
}

/// One account's limit, used up or over, with what its conversations kept for it.
async fn quota_card(daemon: &Daemon, alert: &QuotaAlert) -> Card {
    let kept = match alert.event {
        AlertEvent::Reached { .. } | AlertEvent::ReachedUndated => Vec::new(),
        AlertEvent::Restored => {
            let is_desktop_second = daemon.instances.get(alert.account).is_none_or(|handle| {
                handle
                    .engine_standing(Some(ClaudeEngine::Desktop))
                    .is_second
            });
            let account = InstanceId::from(alert.account.as_uuid());
            daemon
                .chat
                .kept_for_window(account, &alert.kind, is_desktop_second)
                .await
        }
    };
    let card = news::quota(alert, &kept, Timestamp::now());
    if has_several_providers(daemon, alert.account).await {
        news::naming_claude(card)
    } else {
        card
    }
}

async fn has_several_providers(daemon: &Daemon, account: cm_model::InstanceId) -> bool {
    let read = daemon
        .store
        .call(move |store| store.instance(account))
        .await;
    let Ok(Some(account)) = read else {
        return false;
    };
    let had = Provider::ALL.into_iter().filter(|of| account.has(*of));
    had.count() > 1
}

async fn follow_accounts(
    daemon: Arc<Daemon>,
    mut events: Receiver<Event>,
    shutdown: CancellationToken,
) {
    let window = &daemon.notice_window;
    let mut follower = accounts::Follower::new(Arc::clone(window));
    let default_place = daemon.paths.data_dir().display().to_string();
    let mut moves = moves::Follower::new(Arc::clone(window), default_place);
    let mut is_behind = true;
    loop {
        if std::mem::take(&mut is_behind) {
            match crate::views::instance_views(&daemon).await {
                Ok(views) => {
                    follower.all(&views);
                    moves.all(&views);
                }
                Err(error) => {
                    tracing::warn!(code = %error.code, "could not read the accounts for the notices");
                }
            }
        }
        tokio::select! {
            () = shutdown.cancelled() => return,
            event = events.recv() => match event {
                Ok(event) => {
                    follower.hear(&event);
                    moves.hear(&event);
                }
                Err(RecvError::Lagged(_)) => is_behind = true,
                Err(RecvError::Closed) => return,
            },
        }
    }
}

async fn follow_member(
    daemon: Arc<Daemon>,
    mut follower: member::Follower,
    mut changes: watch::Receiver<u64>,
    shutdown: CancellationToken,
) {
    loop {
        tokio::select! {
            () = shutdown.cancelled() => return,
            changed = changes.changed() => if changed.is_err() {
                return;
            },
        }
        follower.hear(daemon.auth.signed_in_user());
    }
}

/// The language the titles are given in.
fn list_language(daemon: &Daemon) -> ListLanguage {
    ListLanguage::of(Some(match daemon.language() {
        Language::En => "en",
        Language::ZhTw => "zh-TW",
        Language::ZhCn => "zh-CN",
        Language::Ja => "ja",
    }))
}

/// Where the followers read in the running daemon.
struct OfDaemon(Arc<Daemon>);

impl chats::Source for OfDaemon {
    fn live(&self) -> Vec<ChatListEntry> {
        self.0.chat.live_everywhere()
    }

    async fn glance(&self, chat: &ChatRef) -> Option<Glance> {
        self.0.chat.glance(chat).await.ok()
    }

    async fn title(&self, entry: &ChatListEntry) -> String {
        let titles = &self.0.chat_titles;
        titles.ready([entry.chat.instance]).await;
        titles.title(entry, list_language(&self.0))
    }
}

impl crew::Source for OfDaemon {
    fn projects(&self) -> Vec<CrewProject> {
        self.0.crew.projects()
    }

    fn goals(&self, project: &str) -> Vec<CrewGoal> {
        self.0.crew.goals(project).unwrap_or_default()
    }

    fn goal(&self, goal: &str) -> Option<CrewGoal> {
        self.0.crew.goal_view(goal).ok()
    }

    fn task(&self, task: &str) -> Option<CrewTask> {
        self.0.crew.open_view(task)
    }

    fn goal_of(&self, chat: &ChatRef) -> Option<String> {
        self.0.crew.goal_of_session(&chat.session)
    }

    async fn inbox(&self, project: &str) -> Option<CrewInbox> {
        self.0.crew.inbox(project).await.ok()
    }

    fn beside_inbox(&self, project: &str) -> Vec<CrewTask> {
        self.0.crew.waiting_beside_inbox(project)
    }

    fn workers_down(&self) -> HashSet<TeamMemberRef> {
        self.0.crew.workers_down()
    }

    async fn thread(&self, thread: &str) -> Option<CrewThread> {
        self.0.crew.board_look(thread).await.ok()
    }

    async fn is_watching(&self, goal: &CrewGoal) -> bool {
        let watches = self.0.crew.watches(&goal.project).await.unwrap_or_default();
        watches.iter().any(|watch| {
            watch.goal == goal.id && watch.task.is_none() && watch.state == CrewWatchState::Pending
        })
    }

    async fn glance(&self, chat: &ChatRef) -> Option<Glance> {
        self.0.chat.glance(chat).await.ok()
    }
}
