//! What the account's runtime did on its own: Linux idled out, powered off, or crashed,
//! Claude Code was set up, the proxy's health changed, or a sign-in finished.
//!
//! Reports arrive in order but can be late: a stop the actor asked for is reported after the
//! actor already settled it, and is ignored then.

use cm_proto::{
    ApiError, Event, InstanceState, Notice, NoticeCode, ProxyHealth, ProxyHealthChanged, SetupState,
};

use super::Actor;
use crate::runtime::{Account, RuntimeUpdate};

impl Actor {
    pub(super) fn runtime_update(&mut self, update: RuntimeUpdate) {
        match update {
            // Read before the account lost its Claude.
            RuntimeUpdate::ClaudeCode(_)
            | RuntimeUpdate::Engines(_)
            | RuntimeUpdate::SignedIn { .. }
                if !self.instance.has_claude => {}
            RuntimeUpdate::Stopping => {
                if self.state() == InstanceState::Running {
                    self.set_state(InstanceState::Stopping);
                }
            }
            RuntimeUpdate::Stopped { is_idle } => {
                if self.is_up_by_itself() {
                    self.ended_by_itself(None, is_idle);
                }
            }
            RuntimeUpdate::Failed(error) => {
                if self.is_up_by_itself() {
                    self.ended_by_itself(Some(error), false);
                }
            }
            RuntimeUpdate::Setup(setup) => {
                if matches!(
                    self.state(),
                    InstanceState::Running | InstanceState::Starting { .. }
                ) {
                    self.setup_changed(setup);
                }
            }
            RuntimeUpdate::Health(health) => {
                // Without a proxy there is no health to show; `lastError` says why.
                if self.state().is_active() && self.lost_proxy.is_none() {
                    self.health_changed(health);
                }
            }
            RuntimeUpdate::ClaudeCode(claude_code) => {
                let is_up = matches!(
                    self.state(),
                    InstanceState::Running | InstanceState::Starting { .. }
                );
                let claude_code = claude_code.filter(|_| is_up);
                if self.status.borrow().claude_code != claude_code {
                    self.status
                        .send_modify(|status| status.claude_code = claude_code);
                    self.publish_status();
                }
            }
            RuntimeUpdate::Conversations => {
                // Whoever follows the status looks at the account's conversations again.
                if self.state() == InstanceState::Running {
                    let progress = self.account.as_ref().and_then(Account::conversation_move);
                    tracing::debug!(
                        instance = %self.instance.id,
                        ?progress,
                        "the conversation view changed"
                    );
                    self.publish_status();
                }
            }
            RuntimeUpdate::Engines(engines) => {
                self.context
                    .auth
                    .copies()
                    .observe_second(self.instance.id, engines.second_email.as_deref());
                let is_same = self.status.borrow().engines.as_deref() == Some(&engines);
                if !is_same {
                    self.status
                        .send_modify(|status| status.engines = Some(Box::new(engines)));
                    self.publish_status();
                }
            }
            RuntimeUpdate::ProxyLost(error) => self.proxy_lost(error),
            RuntimeUpdate::ProxyRestored => self.proxy_restored(),
            RuntimeUpdate::SignedIn {
                email,
                is_from_desktop,
                has_ended,
            } => {
                // Before anyone hears of it: a copy of a seat must not start again meanwhile.
                self.context
                    .auth
                    .copies()
                    .observe(self.instance.id, email.as_deref());
                let has_ended = has_ended && email.is_some();
                let is_from_desktop = is_from_desktop && email.is_some();
                let (was_named, was_from_desktop, was_ended) = {
                    let status = self.status.borrow();
                    (
                        status.signed_in_as.clone(),
                        status.signed_in_from_desktop,
                        status.sign_in_ended,
                    )
                };
                if was_named != email
                    || was_from_desktop != is_from_desktop
                    || was_ended != has_ended
                {
                    if has_ended != was_ended {
                        tracing::info!(instance = %self.instance.id, has_ended, "the sign-in of Claude Code changed");
                    }
                    self.status.send_modify(|status| {
                        status.signed_in_as = email;
                        status.signed_in_from_desktop = is_from_desktop;
                        status.sign_in_ended = has_ended;
                    });
                    self.publish_status();
                }
            }
        }
    }

    /// Takes over what the runtime knows right after a boot: a crash that may have happened
    /// in between, and the proxy's health if it did not change during the boot. Setup is
    /// always reported in order by the runtime, so it is not read here. Also reads who is
    /// signed in.
    pub(super) fn adopt_runtime_now(&mut self) {
        let Some(Account::Real(account)) = self.account.clone() else {
            return;
        };
        let (health, ended) = account.current();
        if let Some(ended) = ended {
            self.runtime_update(ended);
            return;
        }
        if self.status.borrow().proxy_health.is_none() && self.lost_proxy.is_none() {
            self.health_changed(health);
        }
        account.refresh_signed_in(1);
    }

    /// Running, or stopping because Linux decided to (the actor's own stops settle first).
    fn is_up_by_itself(&self) -> bool {
        matches!(
            self.state(),
            InstanceState::Running | InstanceState::Stopping
        ) && self.boot.is_none()
    }

    fn ended_by_itself(&mut self, error: Option<ApiError>, is_idle: bool) {
        let reason = if is_idle {
            NoticeCode::IdleStopped
        } else {
            NoticeCode::InstanceStopping
        };
        self.end_sessions(reason);
        match error {
            Some(error) => {
                tracing::warn!(instance = %self.instance.id, code = %error.code, "Linux stopped unexpectedly");
                self.machine = None;
                self.idle_deadline = None;
                self.status.send_modify(|status| {
                    status.last_error = Some(error.clone());
                    status.pending_restart = false;
                    status.sessions = 0;
                    status.setup = None;
                    status.claude_code = None;
                    status.proxy_health = None;
                    status.receiver_plugins.clear();
                });
                self.set_state(InstanceState::Failed { error });
            }
            None => {
                tracing::info!(instance = %self.instance.id, is_idle, "Linux stopped by itself");
                self.settle_stopped();
                if is_idle {
                    self.context.events.publish(Event::Notice(Notice::new(
                        NoticeCode::IdleStopped,
                        Some(self.instance.id),
                    )));
                }
            }
        }
    }

    fn setup_changed(&mut self, setup: SetupState) {
        if self.status.borrow().setup.as_ref() == Some(&setup) {
            return;
        }
        if let SetupState::Failed { error } = &setup {
            let mut notice = Notice::new(NoticeCode::SetupFailed, Some(self.instance.id));
            if let Some(detail) = error.param("detail") {
                notice.params.insert("detail".into(), detail.to_owned());
            }
            self.context.events.publish(Event::Notice(notice));
        }
        let is_done = setup == SetupState::Done;
        self.status.send_modify(|status| status.setup = Some(setup));
        self.publish_status();
        // Setup kept the account busy; now it may idle.
        self.reschedule_idle();
        if is_done && let Some(account) = &self.account {
            account.refresh_signed_in(1);
        }
    }

    fn health_changed(&mut self, health: ProxyHealth) {
        if self.status.borrow().proxy_health == Some(health) {
            return;
        }
        self.status
            .send_modify(|status| status.proxy_health = Some(health));
        self.publish_status();
        self.context
            .events
            .publish(Event::ProxyHealth(ProxyHealthChanged {
                instance: self.instance.id,
                proxy: self.instance.proxy_id,
                health,
            }));
    }

    /// The account lost its proxy while up: its network is cut off, and `lastError` says why
    /// until it has a proxy again.
    fn proxy_lost(&mut self, error: ApiError) {
        self.lost_proxy = Some(error.clone());
        if !self.state().is_active() {
            return;
        }
        self.status.send_modify(|status| {
            status.last_error = Some(error);
            status.proxy_health = None;
        });
        self.publish_status();
    }

    fn proxy_restored(&mut self) {
        let Some(lost) = self.lost_proxy.take() else {
            return;
        };
        if self.status.borrow().last_error.as_ref() == Some(&lost) {
            self.status.send_modify(|status| status.last_error = None);
            self.publish_status();
        }
        if self.state().is_active()
            && let Some(Account::Real(account)) = self.account.clone()
        {
            let (health, _) = account.current();
            self.health_changed(health);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use cm_model::{
        Color, Environment, Instance, InstanceId, InstanceName, Locale, Preferences, ProxyId,
        Resources, Slot, Timezone,
    };
    use cm_proto::{InstanceState, InstanceStatus};
    use jiff::Timestamp;
    use tokio::sync::{mpsc, watch};

    use super::super::{Actor, ActorParts};
    use crate::engines;
    use crate::events::EventBus;
    use crate::instance::ActorContext;
    use crate::instance::command::Command;
    use crate::runtime::{NoRuntime, RuntimeUpdate};

    struct Running {
        commands: mpsc::UnboundedSender<Command>,
        status: watch::Receiver<InstanceStatus>,
    }

    /// An actor whose account shows as running, with no runtime behind it.
    fn running() -> Running {
        running_with(true)
    }

    /// The same for an account with Codex, which may have no Claude.
    fn running_with(has_claude: bool) -> Running {
        let instance = Instance {
            id: InstanceId::generate(),
            slot: Slot::FIRST,
            name: InstanceName::parse("Work").unwrap(),
            color: Color::Blue,
            proxy_id: Some(ProxyId::generate()),
            environment: Environment {
                timezone: Timezone::utc(),
                locale: Locale::parse("en_US.UTF-8").unwrap(),
            },
            resources: Resources::DEFAULT,
            proxy_location_override: None,
            follow_proxy_region: Some(false),
            is_timezone_settled: true,
            hardware: cm_model::HardwareProfile::default(),
            share_sessions: true,
            sync_host_sessions: false,
            lan_access: false,
            claude_options: Vec::new(),
            task_limit: None,
            build_place: Default::default(),
            engine: Default::default(),
            has_claude,
            has_codex: !has_claude,
            claude_version: None,
            avatar: None,
            disk_location: None,
            sort_order: 0,
            created_at: Timestamp::UNIX_EPOCH,
            updated_at: Timestamp::UNIX_EPOCH,
        };
        let context = Arc::new(ActorContext {
            events: EventBus::new(),
            auth: crate::auth::Auth::unchecked(),
            runtime: Err(NoRuntime::NotChosen),
            preferences: watch::channel(Preferences::default()).1,
            idle_unit: Duration::from_secs(60),
            stop_timeout: Duration::from_secs(15),
            lifecycle: tokio::sync::RwLock::default(),
            desktop: Default::default(),
            regions: crate::region::Regions::new(Default::default()),
        });
        let mut status = InstanceStatus::stopped(Timestamp::now());
        status.state = InstanceState::Running;
        let (status, status_receiver) = watch::channel(status);
        let (commands, receiver) = mpsc::unbounded_channel();
        let actor = Actor::new(ActorParts {
            instance,
            context,
            account: None,
            status,
            commands: receiver,
            myself: commands.downgrade(),
            running_stop: Default::default(),
            engine_setting: Default::default(),
            providers: Default::default(),
        });
        tokio::spawn(actor.run());
        Running {
            commands,
            status: status_receiver,
        }
    }

    /// Tells the actor who Linux is signed in as, and what its status says after.
    async fn signed_in(
        actor: &mut Running,
        email: Option<&str>,
        has_ended: bool,
    ) -> (Option<String>, bool) {
        actor
            .commands
            .send(Command::Runtime(RuntimeUpdate::SignedIn {
                email: email.map(str::to_owned),
                is_from_desktop: false,
                has_ended,
            }))
            .unwrap();
        tokio::time::timeout(Duration::from_secs(5), actor.status.changed())
            .await
            .unwrap()
            .unwrap();
        let status = actor.status.borrow_and_update();
        (status.signed_in_as.clone(), status.sign_in_ended)
    }

    #[tokio::test(start_paused = true)]
    async fn late_news_of_a_claude_that_is_gone_is_not_shown() {
        let actor = running_with(false);
        let version = cm_proto::ClaudeCodeStatus {
            version: Some("2.1.325".into()),
            pinned: None,
        };
        for update in [
            RuntimeUpdate::SignedIn {
                email: Some("seat@example.com".into()),
                is_from_desktop: false,
                has_ended: true,
            },
            RuntimeUpdate::Engines(engines::choice::view(&Default::default())),
            RuntimeUpdate::ClaudeCode(Some(version)),
        ] {
            actor.commands.send(Command::Runtime(update)).unwrap();
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
        assert!(!actor.status.has_changed().unwrap());
    }

    #[tokio::test(start_paused = true)]
    async fn an_ended_sign_in_shows_until_claude_code_is_signed_in_again() {
        let mut actor = running();
        let seat = Some("seat@example.com".to_owned());
        assert_eq!(
            signed_in(&mut actor, seat.as_deref(), true).await,
            (seat.clone(), true),
            "the account is still named"
        );
        assert_eq!(
            signed_in(&mut actor, seat.as_deref(), false).await,
            (seat.clone(), false)
        );
        assert_eq!(
            signed_in(&mut actor, seat.as_deref(), true).await,
            (seat.clone(), true)
        );
        assert_eq!(
            signed_in(&mut actor, None, true).await,
            (None, false),
            "nobody signed in has no sign-in to end"
        );
    }
}
