//! `chat.start`: a conversation in a chat tab's host, new or taken up, under a session id the
//! daemon makes for a new one. The first message, when there is one, goes as the tab's first
//! `send` and waits in the engine's queue until `claude` can take it.
//!
//! A fork has no id of its own until its plugin names it: until then it goes by a stand-in the
//! runner makes (never the id it came from, which another tab may have open), which its start
//! answers with. Once named, its viewers follow it to its own id (`followed`), and the stand-in
//! only answers `other_chat`. So does a new conversation with Codex, whose server names it.

use std::collections::HashMap;
use std::sync::Arc;

use cm_model::Provider;
use cm_proto::chat::desktop::DesktopWorktreeBase;
use cm_proto::chat::limits::{MAX_TERMINAL_COLS, MAX_TERMINAL_ROWS};
use cm_proto::chat::{
    ChatAction, ChatCommand, ChatCommandResult, ChatRef, ChatStarted, InstanceId, PermissionModeId,
    SendWhen, StartChat, ViewerRequest,
};
use cm_proto::{ApiError, ErrorCode, PluginActor, TtySize};
use tokio::time::Instant;

use super::handlers::check;
use super::keys::Remembered;
use super::plugin_chats;
use super::plugin_tier::{self, PluginLaunch};
use super::provider::Said;
use super::runner::config::WorktreeBase;
use super::runners::{DeliveredImage, LaunchChoice, LaunchStart, RunnerConfig, WorktreeLaunch};
use super::service::{ChatRefStart, ChatService, Found, Live};
use super::viewers::Viewer;

pub(crate) type Starts = HashMap<cm_model::InstanceId, Remembered<ChatRefStart>>;

impl ChatService {
    /// `chat.start`: a desktop tab's in its host (`host`); a phone's in a host the service
    /// makes for it (`phone_hosts.rs`), new conversations only.
    pub(crate) async fn start(
        self: &Arc<Self>,
        viewer: &Viewer,
        start: StartChat,
    ) -> Result<ChatStarted, ApiError> {
        self.start_in_worktree(viewer, start, None).await
    }

    /// [`Self::start`], for a phone's new conversation in `worktree` of its folder's project when
    /// it names one: the service starts that itself, since a phone's `chat.start` names no
    /// worktree (`worktreeStart` is a tab's).
    pub(crate) async fn start_in_worktree(
        self: &Arc<Self>,
        viewer: &Viewer,
        mut start: StartChat,
        worktree: Option<WorktreeLaunch>,
    ) -> Result<ChatStarted, ApiError> {
        let plugin = viewer.as_plugin().cloned();
        if let Some(plugin) = &plugin {
            plugin_chats::check_start(plugin, &mut start)?;
        }
        check(start.validate())?;
        check(start.check_rights(&viewer.capabilities))?;
        let is_own_host = start.host.is_none();
        if is_own_host && (viewer.is_desktop() || start.resume.is_some()) {
            return Err(super::unsupported());
        }
        if worktree.is_some() && !is_own_host {
            return Err(super::unsupported());
        }
        let instance = start.instance;
        // A plugin's keys are its own: it never gets back what another start of the account made.
        let key = match &plugin {
            Some(plugin) => format!("plugin {} {}", plugin.id, start.key),
            None => start.key.clone(),
        };
        let is_fork = start.resume.as_ref().is_some_and(|resume| resume.is_fork);
        let resumed = start
            .resume
            .as_ref()
            .filter(|resume| !resume.is_fork)
            .map(|resume| ChatRef {
                instance,
                session: resume.session.to_ascii_lowercase(),
            });
        let takes_over = start.resume.as_ref().is_some_and(|resume| resume.take_over);
        let by_saved = match &start.resume {
            Some(resume) => Some(self.provider_of(model_id(instance), &resume.session).await),
            None => None,
        };
        // A disk takes its time to answer: the starts of other accounts do not wait for it. Where
        // the conversation is open is asked last: that it is open nowhere holds for seconds only.
        let ready = self
            .surroundings
            .archive
            .check_ready(model_id(instance))
            .await;
        let ahead = match &resumed {
            Some(chat) if !takes_over && by_saved == Some(Provider::Claude) => {
                self.ahead(chat, self.open_in_desktop(chat)).await
            }
            _ => None,
        };
        let mut starts = self.starts.lock().await;
        if let Some(started) = remembered(&mut starts, &start).get(&key, Instant::now()) {
            return Ok(started);
        }
        ready?;
        if let Some(plugin) = &plugin
            && self.running_for(&plugin.id) >= plugin_chats::MAX_PER_PLUGIN
        {
            return Err(ApiError::invalid_request(format!(
                "a plugin runs at most {} conversations at once",
                plugin_chats::MAX_PER_PLUGIN
            ))
            .with_param("reason", "too_many_conversations"));
        }
        let tab_host = match &start.host {
            Some(id) => Some(
                self.surroundings
                    .hosts
                    .get(id, |account| (self.surroundings.accounts)(account))
                    .await?,
            ),
            None => None,
        };
        if let Some(host) = &tab_host {
            if host.instance != model_id(instance) {
                return Err(ApiError::invalid_request(
                    "the chat host is another account's",
                ));
            }
            if self.runs_in(&host.id) {
                return Err(ApiError::new(
                    ErrorCode::Conflict,
                    "the chat host already runs a conversation",
                ));
            }
        }
        let said = Said {
            by_start: start.provider.and_then(cm_proto::provider::known),
            by_saved,
            by_host: tab_host.as_ref().map(|host| host.provider),
        };
        let has = self
            .surroundings
            .archive
            .providers(model_id(instance))
            .await;
        let provider = said.settle(&has, plugin.is_some())?;
        // Claude Desktop and the app's own engine run conversations with Claude alone.
        let is_claudes = provider.is_claude();
        let mut left = None;
        if let Some(chat) = &resumed {
            if is_claudes {
                self.refuse_what_goes_to_desktop(&chat.session)?;
            }
            // One `claude` for one conversation, under whichever account sees it: the app's own
            // engine may run this one.
            if is_claudes && self.surroundings.hosts.app_runs_claude(&chat.session) {
                return Err(super::claims::runs_on_app());
            }
            let ended = match self.find(&self.resolve(chat)) {
                Found::Live(live) if live.runner.status().borrow().ended.is_none() => {
                    return Err(super::claims::runs_on_daemon());
                }
                Found::Live(live) => Some(live),
                Found::Ended { .. } | Found::Closed => None,
            };
            if is_claudes
                && !takes_over
                && let Some(found) = self.still(ahead, self.open_in_desktop(chat)).await
            {
                tracing::info!(instance = %found.account, unsure = found.is_unsure, "a start was kept from a conversation Claude Desktop has open");
                return Err(super::claims::open_in_desktop(found));
            }
            // One that ended only stays to be read: it gives way to the start that takes it up.
            if let Some(live) = ended {
                live.runner.give_way().await;
                left = Some(live.host.id.clone());
            }
        }
        let images = self.images.take(instance, &start.images)?;
        // Made once nothing else can refuse the start.
        let host = match tab_host {
            Some(host) => host,
            None => {
                let record = own_record(plugin.as_deref());
                match self.own_host(&start, provider, record).await {
                    Ok(host) => host,
                    Err(error) => {
                        self.images.put_back(instance, &start.images);
                        return Err(error);
                    }
                }
            }
        };
        let kept = match &start.resume {
            Some(resume) => {
                self.kept_for(host.instance, &host.id, resume, left.as_deref())
                    .await
            }
            None => None,
        };
        let mut config = config(&start, provider);
        if worktree.is_some() {
            config.launch.worktree = worktree;
        }
        if let Some(plugin) = &plugin {
            config.launch.plugin = Some(PluginLaunch::new(PluginActor::clone(plugin)));
            config.launch.mode = Some(plugin_tier::mode(start.mode));
        }
        if is_claudes {
            self.inherit_engine(&start, &mut config.launch).await;
        }
        if let Some(kept) = &kept
            && let Some(saved) = kept.config(&host).await
        {
            config = taken_up(saved, config);
        }
        config.recovery = self.recovery();
        let is_stand_in = config.has_stand_in();
        let runner = match self.starter().start(Arc::clone(&host), config) {
            Ok(runner) => runner,
            Err(error) => {
                self.images.put_back(instance, &start.images);
                if is_own_host {
                    self.surroundings.hosts.remove(&host).await;
                }
                return Err(error);
            }
        };
        if let Some(kept) = kept {
            kept.forget_queue().await;
        }
        let live = Arc::new(Live::new(runner, host, is_stand_in));
        live.host.set_runs_for_plugin(plugin.is_some());
        self.add(Arc::clone(&live));
        super::monitor::spawn(self, &live);
        tracing::info!(host = %live.host.id, instance = %instance, %provider, is_fork, "started a conversation");
        let chat = live.chat();
        let started = ChatStarted {
            chat: chat.clone(),
            host: Some(live.host.id.clone()),
        };
        remembered(&mut starts, &start).put(&key, started.clone(), Instant::now());
        drop(starts);
        if viewer.is_desktop() && start.resume.is_none() && start.parent.is_none() {
            self.known.desktop_started(instance, provider, start.mode);
        }
        let has_message = !start.text.trim().is_empty() || !start.images.is_empty();
        if has_message {
            let message = FirstMessage {
                key: start.key.clone(),
                text: start.text.clone(),
                images: start.images.clone(),
            };
            let _ = self
                .first_message(viewer, &live, chat, message, images)
                .await;
        }
        Ok(started)
    }

    /// What the start `key` in `instance` is answered when it is sent again, instead of `was`;
    /// with none it starts anew.
    pub(super) async fn change_start(
        &self,
        instance: InstanceId,
        key: &str,
        was: &ChatStarted,
        now: Option<ChatStarted>,
    ) {
        let mut starts = self.starts.lock().await;
        if let Some(remembered) = starts.get_mut(&model_id(instance)) {
            remembered.change(key, was, now);
        }
    }

    /// Queues a new conversation's first message: what the conversation made of it.
    pub(super) async fn first_message(
        &self,
        viewer: &Viewer,
        live: &Live,
        chat: ChatRef,
        message: FirstMessage,
        images: Vec<DeliveredImage>,
    ) -> Result<ChatCommandResult, ApiError> {
        let command = ChatCommand {
            chat,
            key: message.key,
            action: ChatAction::Send {
                text: message.text,
                images: message.images,
                when: SendWhen::Queue,
            },
            viewer: None,
        };
        let request = cm_chat::conversation::ViewerCommand {
            viewer: viewer.reference(),
            kind: viewer.kind(),
            is_persons: viewer.is_person(),
            capabilities: viewer.capabilities.clone(),
            command,
            images: images.iter().map(|image| image.image.clone()).collect(),
            checked: None,
        };
        match live.runner.command(request, images).await {
            Ok(Ok(result)) => Ok(result),
            Ok(Err(refusal)) => {
                tracing::warn!(host = %live.host.id, error = %refusal, "the first message was not taken");
                Err(super::refusals::refused(refusal))
            }
            Err(_) => {
                tracing::warn!(host = %live.host.id, "the conversation ended at its start");
                Err(super::refusals::ended())
            }
        }
    }
}

/// A new conversation's first message, as a viewer sent it.
pub(super) struct FirstMessage {
    pub(super) key: String,
    pub(super) text: String,
    pub(super) images: Vec<String>,
}

/// The record of the host the service makes for a start with no tab: a plugin's, else a phone's.
fn own_record(plugin: Option<&PluginActor>) -> cm_proto::ChatRecord {
    plugin.map_or_else(super::phone_hosts::record, plugin_chats::record)
}

/// The keys of starts in `start`'s account.
fn remembered<'a>(starts: &'a mut Starts, start: &StartChat) -> &'a mut Remembered<ChatRefStart> {
    starts.entry(model_id(start.instance)).or_default()
}

fn model_id(instance: InstanceId) -> cm_model::InstanceId {
    cm_model::InstanceId::from(instance.as_uuid())
}

fn config(start: &StartChat, provider: Provider) -> RunnerConfig {
    let launch = match &start.resume {
        Some(resume) if resume.is_fork => LaunchStart::Fork {
            session: resume.session.to_ascii_lowercase(),
        },
        Some(resume) => LaunchStart::Resume {
            session: resume.session.to_ascii_lowercase(),
        },
        None => LaunchStart::New {
            session: uuid::Uuid::new_v4().hyphenated().to_string(),
        },
    };
    let choice = LaunchChoice {
        provider,
        mode: start.mode,
        model: start.model.clone(),
        effort: start.effort.clone(),
        tier: None,
        worktree: worktree_launch(start),
        engine: start.engine,
        last_engine: None,
        plugin: None,
    };
    let mut config = RunnerConfig::new(launch, choice);
    config.size = start.size.map(|size| TtySize {
        cols: size.cols.min(MAX_TERMINAL_COLS),
        rows: size.rows.min(MAX_TERMINAL_ROWS),
    });
    config.parent.clone_from(&start.parent);
    config.brings_back = start.resume.as_ref().is_some_and(|resume| resume.unarchive);
    // A tab another conversation started is Claude's own: it counts toward the task limit.
    config.is_sub_session = start.parent.is_some();
    config
}

/// The worktree `claude` starts in: a tab's as it chose it, else one named alone, made from
/// the CLI's own base.
fn worktree_launch(start: &StartChat) -> Option<WorktreeLaunch> {
    let Some(chosen) = &start.worktree_start else {
        return start.worktree.clone().map(|name| WorktreeLaunch {
            name: Some(name),
            ..WorktreeLaunch::default()
        });
    };
    Some(WorktreeLaunch {
        name: chosen.name.clone(),
        base: match chosen.base {
            Some(DesktopWorktreeBase::Head) => WorktreeBase::Head,
            Some(DesktopWorktreeBase::Fresh | DesktopWorktreeBase::Unknown) | None => {
                WorktreeBase::Fresh
            }
        },
        sets_base: chosen.sets_base,
        is_existing: chosen.is_existing,
    })
}

/// [繼續]: the conversation as it was kept, in what this start chose where it chose. Full access
/// this start did not choose comes back as the default, as when its runner starts again
/// (`supervisor.rs`); a 駕駛員's and a member's stays.
fn taken_up(mut kept: RunnerConfig, asked: RunnerConfig) -> RunnerConfig {
    let RunnerConfig {
        launch,
        size,
        parent,
        is_sub_session,
        brings_back,
        ..
    } = asked;
    let kept_mode = match kept.launch.mode {
        Some(PermissionModeId::Bypass) if kept.owned.is_none() => Some(PermissionModeId::Default),
        mode => mode,
    };
    kept.launch.provider = launch.provider;
    kept.launch.mode = launch.mode.or(kept_mode);
    kept.launch.model = launch.model.or(kept.launch.model);
    kept.launch.effort = launch.effort.or(kept.launch.effort);
    kept.launch.tier = launch.tier.or(kept.launch.tier);
    kept.launch.engine = launch.engine.or(kept.launch.engine);
    kept.launch.last_engine = launch.last_engine.or(kept.launch.last_engine);
    kept.size = size.or(kept.size);
    kept.parent = parent.or(kept.parent);
    kept.is_sub_session |= is_sub_session;
    kept.brings_back = brings_back;
    kept
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::super::runner::config::{OwnServer, OwnedLaunch};
    use super::*;

    fn resumed(mode: Option<PermissionModeId>) -> RunnerConfig {
        RunnerConfig::new(
            LaunchStart::Resume {
                session: "33333333-2222-4333-8444-555555555555".into(),
            },
            LaunchChoice {
                mode,
                ..LaunchChoice::default()
            },
        )
    }

    #[test]
    fn one_is_brought_back_for_the_start_that_says_so() {
        let mut asked = resumed(None);
        asked.brings_back = true;
        assert!(taken_up(resumed(None), asked).brings_back);
        assert!(!taken_up(resumed(None), resumed(None)).brings_back);
    }

    /// Such as one a phone started with full access, taken up from the computer.
    #[test]
    fn full_access_comes_back_only_when_this_start_chose_it() {
        let taken = |kept, asked| taken_up(resumed(kept), resumed(asked)).launch.mode;
        let bypass = Some(PermissionModeId::Bypass);
        let plan = Some(PermissionModeId::Plan);
        assert_eq!(taken(bypass, None), Some(PermissionModeId::Default));
        assert_eq!(taken(bypass, plan), plan);
        assert_eq!(taken(bypass, bypass), bypass);
        assert_eq!(taken(plan, None), plan);
        assert_eq!(taken(None, None), None);
    }

    #[test]
    fn a_member_keeps_its_full_access() {
        let mut kept = resumed(Some(PermissionModeId::Bypass));
        kept.owned = Some(OwnedLaunch {
            server: OwnServer::Member("builtin:task/t1/k0123456789ab".into()),
            instructions: "Do it.".into(),
            env: Vec::new(),
            person: Default::default(),
            ready_within: Duration::from_secs(90),
            fallback_mode: None,
        });
        assert_eq!(
            taken_up(kept, resumed(None)).launch.mode,
            Some(PermissionModeId::Bypass)
        );
    }
}
