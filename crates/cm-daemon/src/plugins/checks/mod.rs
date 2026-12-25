//! What some methods need beyond the gate when a plugin calls them (`docs/plugins.md`〈閘門〉):
//! parameters only the person may give are refused before the daemon sees them, texts plugins
//! may not read are left out of answers and events, and heavy answers are shared. Only plugins'
//! calls pass here; the app, phones and `cm` reach the methods as before.

mod accounts;
mod cache;
mod conversations;
mod crew;
mod folders;
mod ports;
mod share_pages;
mod ssh;
mod system;

use std::borrow::Cow;

use cm_plugin_channel::ApiError;
use cm_proto::Event;
use cm_proto::method::Method;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

pub(crate) use self::cache::Shared;
use super::calls::Context;
use super::errors;
use super::grant::Grant;

/// A method's own check; the registry names the one each method needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Check {
    /// One account in the answer, without what scripts printed.
    Account,
    Accounts,
    /// How an account stands, as `accounts.start` answers.
    AccountStatus,
    /// An account's usage, without the plan Codex's is on.
    AccountQuota,
    SystemStatus,
    Doctor,
    DiskUsage,
    /// All preferences in the answer, without voice input's.
    Prefs,
    SharePages,
    DetectAgents,
    CrewWorkers,
    CrewTasks,
    CrewTaskDetail,
    /// A task in the answer, without what it runs.
    CrewTask,
    /// A message's receipt, its task without what it runs.
    CrewSent,
    CrewInbox,
    CrewDigest,
    CrewGoals,
    /// A goal in the answer, without its rules.
    CrewGoal,
    CrewLineups,
    CreateAccount,
    UpdateAccount,
    StopAccount,
    StopAllAccounts,
    RenameConversation,
    PinConversation,
    ArrangeProjects,
    LinkConversation,
    UpdatePrefs,
    EnableSharePage,
    SharePageExpiry,
    AddPort,
    UpdatePort,
    RemoveWorktree,
    Dashboard,
    CloseTask,
    OpenGoal,
    UpdateGoal,
    CrewBatch,
    AddFolder,
    FolderReadOnly,
    FolderOfPath,
    AddSshServer,
    SshServerAccess,
}

/// Answers a call that passed the gate, by `check`.
pub(crate) async fn answer(
    context: &Context,
    check: Check,
    method: &'static str,
    params: Value,
) -> Result<Value, ApiError> {
    let call = Call { context, method };
    match check {
        Check::Account => accounts::account(&call, params).await,
        Check::Accounts => accounts::accounts(&call, params).await,
        Check::AccountStatus => accounts::status(&call, params).await,
        Check::AccountQuota => accounts::quota(&call, params).await,
        Check::SystemStatus => system::status(&call, params).await,
        Check::Doctor => system::doctor(&call, params).await,
        Check::DiskUsage => system::disk_usage(&call, params).await,
        Check::Prefs => system::prefs(&call, params).await,
        Check::SharePages => share_pages::list(&call, params).await,
        Check::DetectAgents => crew::detect_agents(&call, params).await,
        Check::CrewWorkers => crew::workers(&call, params).await,
        Check::CrewTasks => crew::tasks(&call, params).await,
        Check::CrewTaskDetail => crew::task_detail(&call, params).await,
        Check::CrewTask => crew::task(&call, params).await,
        Check::CrewSent => crew::sent(&call, params).await,
        Check::CrewInbox => crew::inbox(&call, params).await,
        Check::CrewGoals => crew::goals(&call, params).await,
        Check::CrewGoal => crew::goal(&call, params).await,
        Check::CrewDigest => crew::digest(&call, params).await,
        Check::CrewLineups => crew::lineups(&call, params).await,
        Check::CreateAccount => accounts::create(&call, params).await,
        Check::UpdateAccount => accounts::update(&call, params).await,
        Check::StopAccount => accounts::stop(&call, params).await,
        Check::StopAllAccounts => accounts::stop_all(&call, params).await,
        Check::RenameConversation => conversations::rename(&call, params).await,
        Check::PinConversation => conversations::pin(&call, params).await,
        Check::ArrangeProjects => conversations::arrange(&call, params).await,
        Check::LinkConversation => conversations::link(&call, params).await,
        Check::UpdatePrefs => system::update_prefs(&call, params).await,
        Check::EnableSharePage => share_pages::set_enabled(&call, params).await,
        Check::SharePageExpiry => share_pages::set_expiry(&call, params).await,
        Check::AddPort => ports::add_port(&call, params).await,
        Check::UpdatePort => ports::update_port(&call, params).await,
        Check::RemoveWorktree => crew::remove_worktree(&call, params).await,
        Check::Dashboard => crew::dashboard(&call, params).await,
        Check::CloseTask => crew::close_task(&call, params).await,
        Check::OpenGoal => crew::open_goal(&call, params).await,
        Check::UpdateGoal => crew::update_goal(&call, params).await,
        Check::CrewBatch => crew::batch(&call, params).await,
        Check::AddFolder => folders::add(&call, params).await,
        Check::FolderReadOnly => folders::set_read_only(&call, params).await,
        Check::FolderOfPath => folders::check(&call, params).await,
        Check::AddSshServer => ssh::add(&call, params).await,
        Check::SshServerAccess => ssh::set_access(&call, params).await,
    }
}

/// `event` as plugins hear it: what they may not read is left out.
pub(crate) fn event(event: &Event) -> Cow<'_, Event> {
    let cut = match event {
        Event::InstanceChanged(view) => {
            Event::InstanceChanged(edited(view, |view| accounts::cut_view(view)))
        }
        Event::InstanceStatus(change) => Event::InstanceStatus(edited(change, |change| {
            accounts::cut_status(&mut change.status);
        })),
        Event::PrefsChanged(preferences) => {
            Event::PrefsChanged(edited(preferences, |preferences| {
                system::cut_prefs(preferences);
            }))
        }
        Event::CrewWorkers(workers) => Event::CrewWorkers(edited(workers, |workers| {
            workers.iter_mut().for_each(crew::cut_worker);
        })),
        Event::CrewTask(task) => Event::CrewTask(edited(task, |task| crew::cut_task(task))),
        Event::CrewGoal(goal) => Event::CrewGoal(edited(goal, |goal| crew::cut_goal(goal))),
        Event::CrewInbox(inbox) => Event::CrewInbox(edited(inbox, |inbox| crew::cut_inbox(inbox))),
        Event::CrewLineup(lineup) => {
            Event::CrewLineup(edited(lineup, |lineup| crew::cut_lineup(lineup)))
        }
        _ => return Cow::Borrowed(event),
    };
    Cow::Owned(cut)
}

fn edited<T: Clone>(value: &T, edit: impl FnOnce(&mut T)) -> T {
    let mut value = value.clone();
    edit(&mut value);
    value
}

/// The plugin's call as a check answers it: through the daemon's methods, as the plugin.
pub(super) struct Call<'a> {
    context: &'a Context,
    /// The method the plugin called, by its name on the daemon's socket.
    method: &'static str,
}

impl Call<'_> {
    pub(super) fn grant(&self) -> &Grant {
        self.context.gate.grant()
    }

    pub(super) fn shared(&self) -> &Shared {
        &self.context.shared
    }

    /// The call does as much as `many` of `group` would: see [`super::gate::Gate::take_as_many`].
    pub(super) fn take_as_many(
        &self,
        group: cm_proto::plugin_api::RateGroup,
        many: usize,
    ) -> Result<(), ApiError> {
        self.context.gate.take_as_many(group, many)
    }

    /// The method the plugin called, with `params`.
    pub(super) async fn daemon(&self, params: Value) -> Result<Value, ApiError> {
        self.dispatch(self.method, params).await
    }

    async fn dispatch(&self, method: &str, params: Value) -> Result<Value, ApiError> {
        self.context
            .host
            .dispatch(&self.context.caller, method, params)
            .await
            .map_err(errors::from_daemon)
    }

    /// What `M` answers, for a check to look at.
    pub(super) async fn ask<M: Method>(&self, params: &M::Params) -> Result<M::Output, ApiError> {
        let params = serde_json::to_value(params)
            .map_err(|_| ApiError::internal("a check could not write its question"))?;
        let answer = self.dispatch(M::NAME, params).await?;
        serde_json::from_value(answer)
            .map_err(|_| ApiError::internal("a check could not read the daemon's answer"))
    }
}

/// The parameters as `M` reads them.
pub(super) fn params<M: Method>(params: &Value) -> Result<M::Params, ApiError> {
    serde_json::from_value(params.clone())
        .map_err(|error| ApiError::invalid(format!("the parameters do not fit: {error}")))
}

/// The daemon's answer, cut down by `cut` before the plugin gets it.
pub(super) fn cut<T: Serialize + DeserializeOwned>(
    answer: Value,
    cut: impl FnOnce(&mut T),
) -> Result<Value, ApiError> {
    let mut output: T = serde_json::from_value(answer)
        .map_err(|_| ApiError::internal("the daemon's answer could not be read"))?;
    cut(&mut output);
    serde_json::to_value(output).map_err(|_| ApiError::internal("the answer could not be written"))
}

/// A call a check refuses: `reason` for programs, and the field it is about when there is one.
pub(super) fn refused(reason: &str, field: Option<&str>, message: impl Into<String>) -> ApiError {
    let error = ApiError::denied(message).with_param("reason", reason);
    match field {
        Some(field) => error.with_param("field", field),
        None => error,
    }
}
