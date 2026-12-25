//! The conversations plugins open (`docs/plugins.md`〈插件開的對話〉). A plugin starts one in a
//! folder the person picked for it, on its own host (`{"madeFor": "plugin", "plugin": …}`), and
//! may then send it messages, stop its turn and take back what waits, and read it: only its
//! own, and only while it is its own (a tab of the app that takes it over makes it the person's
//! until the tab gives it back). It never answers a card or changes the mode, model or effort;
//! whatever it says goes in as its words, never the person's (`crate::plugins::said`). Its
//! `claude` only reads, whoever takes it over, until it ends (`super::plugin_tier`).

use std::sync::Arc;

use cm_proto::chat::{
    ChatAction, ChatCommand, ChatItem, ChatItemsPage, ConversationState, ItemBody,
    PermissionModeId, StartChat,
};
use cm_proto::{ApiError, ChatRecord, ErrorCode, PluginActor};

use super::handle::RunnerStatus;
use super::plugin_tier::PluginLaunch;
use super::service::{ChatService, Live};
use crate::chat_host::Host;
use crate::plugins::said;

/// Most conversations one plugin runs at once.
pub(crate) const MAX_PER_PLUGIN: usize = 2;
/// Most hosts of plugins' conversations kept at once, apart from the person's own room.
pub(crate) const MAX_PLUGIN_HOSTS: usize = 16;

const MADE_FOR: &str = "madeFor";
const PLUGIN: &str = "plugin";

/// The record of a host the service makes for `plugin`'s conversation.
pub(super) fn record(plugin: &PluginActor) -> ChatRecord {
    ChatRecord(serde_json::json!({ MADE_FOR: PLUGIN, PLUGIN: plugin }))
}

/// The plugin a host's record says it is the service's own host for; none once a tab took it.
pub(crate) fn made_for(record: &ChatRecord) -> Option<PluginActor> {
    if record.0.get(MADE_FOR).and_then(|made| made.as_str()) != Some(PLUGIN) {
        return None;
    }
    serde_json::from_value(record.0.get(PLUGIN)?.clone()).ok()
}

/// Whether `record` is the service's own host for a plugin's conversation.
pub(crate) fn is_plugins(record: &ChatRecord) -> bool {
    record.0.get(MADE_FOR).and_then(|made| made.as_str()) == Some(PLUGIN)
}

/// A refusal a plugin gets, `denied` by its `reason` (`crate::plugins::errors`).
fn not_its(reason: &str, message: &str) -> ApiError {
    ApiError::invalid_request(message).with_param("reason", reason)
}

/// A conversation a plugin did not open, or that no longer runs here.
pub(super) fn not_its_own() -> ApiError {
    not_its(
        "not_its_conversation",
        "a plugin reaches only the conversations it opened",
    )
}

/// A plugin's conversation that stopped at Claude Code's question whether to trust its folder,
/// which only the person answers (`runner::plugin_start`).
fn folder_not_trusted() -> ApiError {
    ApiError::new(
        ErrorCode::FolderNotTrusted,
        "the conversation stopped at Claude Code's question whether to trust its folder, which only the person answers; it ended",
    )
}

fn only_the_person(field: &str) -> ApiError {
    crate::crew::asker::only_the_persons(&format!("chooses `{field}`")).with_param("field", field)
}

/// Whether `text` holds an `@` the CLI would read a file for: after anything but a letter, a
/// digit or `._-+%` (an e-mail address), and before more than a space.
pub(crate) fn has_mention(text: &str) -> bool {
    let mut previous: Option<char> = None;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        let is_word = previous.is_some_and(|before| {
            before.is_ascii_alphanumeric() || matches!(before, '.' | '_' | '-' | '+' | '%')
        });
        if c == '@' && !is_word && chars.peek().is_some_and(|next| !next.is_whitespace()) {
            return true;
        }
        previous = Some(c);
    }
    false
}

/// A plugin's words before they go in: never an `@` mention, which Claude Code reads files for.
/// The words are looked at as Claude will read them, after the characters the marks leave out
/// are gone.
fn check_words(text: &str) -> Result<(), ApiError> {
    if has_mention(text) || has_mention(&said::delivered(text)) {
        return Err(
            ApiError::invalid_request("a plugin's message may not mention files with @")
                .with_param("reason", "mention")
                .with_param("field", "text"),
        );
    }
    Ok(())
}

/// What a plugin's `chat.start` may not choose, before anything is done; its first message
/// then goes in as its words. Its mode is `default` or `plan`, said every time.
pub(super) fn check_start(plugin: &PluginActor, start: &mut StartChat) -> Result<(), ApiError> {
    let chosen = [
        ("resume", start.resume.is_some()),
        ("host", start.host.is_some()),
        ("parent", start.parent.is_some()),
        ("worktree", start.worktree.is_some()),
        ("worktreeStart", start.worktree_start.is_some()),
        ("size", start.size.is_some()),
        ("engine", start.engine.is_some()),
        ("model", start.model.is_some()),
        ("effort", start.effort.is_some()),
        ("confirmDangerous", start.confirm_dangerous),
        ("images", !start.images.is_empty()),
    ];
    if let Some((field, _)) = chosen.iter().find(|(_, is_chosen)| *is_chosen) {
        return Err(only_the_person(field));
    }
    match start.mode {
        Some(PermissionModeId::Default | PermissionModeId::Plan) => {}
        Some(_) => return Err(only_the_person("mode")),
        None => {
            return Err(ApiError::invalid_request(
                "a plugin's conversation says its mode: default or plan",
            )
            .with_param("field", "mode"));
        }
    }
    if !start.text.trim().is_empty() {
        check_words(&start.text)?;
        start.text = said::words(plugin, &start.text);
    }
    Ok(())
}

/// What a plugin may ask of its conversation: a message, which goes in as its words, a stop, or
/// taking back what waits. Cards, modes, models and the rest are the person's.
pub(super) fn check_command(
    plugin: &PluginActor,
    command: &mut ChatCommand,
) -> Result<(), ApiError> {
    if command.viewer.is_some() {
        return Err(only_the_person("viewer"));
    }
    match &mut command.action {
        ChatAction::Send { text, images, .. } => {
            if !images.is_empty() {
                return Err(only_the_person("images"));
            }
            check_words(text)?;
            *text = said::words(plugin, text);
            Ok(())
        }
        ChatAction::Stop | ChatAction::Unqueue { .. } => Ok(()),
        _ => Err(crate::crew::asker::only_the_persons(
            "answers, and chooses the mode, model or effort",
        )),
    }
}

/// What nobody may change in a conversation a plugin opened, the person who took it over
/// included: its mode, model and effort stay as it started.
pub(super) fn check_fixed(live: &Live, action: &ChatAction) -> Result<(), ApiError> {
    let is_plugins = live.runner.status().borrow().running.plugin.is_some();
    let changes_launch = matches!(
        action,
        ChatAction::SetMode { .. } | ChatAction::SetModel { .. } | ChatAction::SetEffort { .. }
    );
    if is_plugins && changes_launch {
        return Err(ApiError::invalid_request(
            "a conversation a plugin opened keeps the mode, model and effort it started with",
        )
        .with_param("reason", "plugin_conversation"));
    }
    Ok(())
}

/// The conversation is `plugin`'s own now: it was started for it, with its limits, nobody else
/// sent anything in it, and its host is still the one made for it. A host's record alone, which
/// the app writes, never makes one.
pub(super) fn check_owner(plugin: &PluginActor, live: &Live) -> Result<(), ApiError> {
    let (launch, refused) = {
        let status = live.runner.status();
        let status = status.borrow();
        (status.running.plugin.clone(), status.refused)
    };
    let Some(launch) = launch.filter(|launch| launch.plugin.id == plugin.id) else {
        return Err(not_its_own());
    };
    if refused == Some(ErrorCode::FolderNotTrusted) {
        return Err(folder_not_trusted());
    }
    if launch.is_taken_over {
        return Err(not_its(
            "not_its_conversation",
            "the person sent something in this conversation: it is theirs now",
        ));
    }
    match made_for(&live.host.lock().record) {
        Some(owner) if owner.id == plugin.id => Ok(()),
        _ => Err(not_its(
            "not_its_conversation",
            "the person has this conversation open in the app",
        )),
    }
}

/// Whether `live` is a conversation a plugin opened that the person has not taken over.
pub(super) fn is_plugins_still(live: &Live) -> bool {
    is_not_taken_over(&live.runner.status().borrow())
}

fn is_not_taken_over(status: &RunnerStatus) -> bool {
    status
        .running
        .plugin
        .as_ref()
        .is_some_and(|launch| !launch.is_taken_over)
}

/// Whether a conversation a plugin started still runs for it: it is not over, and the person has
/// not taken it over. The end of the plugin's program is then its own
/// ([`ChatService::stop_plugin`]), so it needs no idle rule to end.
pub(super) fn runs_for_plugin(status: &RunnerStatus) -> bool {
    status.ended.is_none() && is_not_taken_over(status)
}

/// `page` as a plugin reads it: the person's and Claude's words, which tools ran and how a turn
/// ended; nothing a tool was given or gave back, no path, card, thought or note's details.
/// Every item is built anew from what may go, so nothing added later goes by itself.
pub(super) fn cut_page(page: &mut ChatItemsPage) {
    for item in &mut page.items {
        *item = cut_item(item);
    }
}

fn cut_item(item: &ChatItem) -> ChatItem {
    let body = match &item.body {
        ItemBody::User {
            text,
            text_total,
            from_queue,
            ..
        } => ItemBody::User {
            text: text.clone(),
            text_total: *text_total,
            images: Vec::new(),
            from_queue: *from_queue,
            is_automatic: false,
            is_report: false,
            reference: None,
        },
        ItemBody::Assistant {
            text,
            text_total,
            is_streaming,
        } => ItemBody::Assistant {
            text: text.clone(),
            text_total: *text_total,
            is_streaming: *is_streaming,
        },
        ItemBody::Tool(call) => ItemBody::Tool(Box::new(cm_proto::chat::ToolCall {
            call: call.call.clone(),
            name: call.name.clone(),
            category: call.category,
            group: call.group.clone(),
            target: None,
            state: call.state,
            is_blocked: call.is_blocked,
            is_refused: call.is_refused,
            file_change: None,
            input: None,
            output: None,
            output_total: None,
            detail: None,
            ended_at: call.ended_at,
            crew: None,
        })),
        ItemBody::Notice { code, .. } => ItemBody::Notice {
            code: code.clone(),
            params: Default::default(),
        },
        ItemBody::TurnEnd {
            reason,
            duration_ms,
            ..
        } => ItemBody::TurnEnd {
            reason: *reason,
            files: Vec::new(),
            duration_ms: *duration_ms,
            tokens: None,
            cost_usd: None,
        },
        _ => ItemBody::Unknown,
    };
    ChatItem {
        id: item.id.clone(),
        order: item.order,
        at: item.at,
        fallback: None,
        body,
    }
}

/// Whether a plugin may read this item's whole text: the person's and Claude's words.
pub(super) fn is_text_for_plugin(body: &ItemBody) -> bool {
    matches!(body, ItemBody::User { .. } | ItemBody::Assistant { .. })
}

/// Whether `folder` (canonical) is one of `picked`, or inside one, by this computer's paths.
pub(crate) fn is_picked(folder: &str, picked: &[String]) -> bool {
    picked
        .iter()
        .any(|one| folder == one || crate::handlers::folders::is_inside(folder, one))
}

impl ChatService {
    /// The conversations `plugin` runs now: ended ones and those the person took over aside.
    pub(super) fn running_for(&self, plugin: &str) -> usize {
        self.lives()
            .iter()
            .filter(|live| {
                let status = live.runner.status();
                let status = status.borrow();
                status.ended.is_none()
                    && !live.runner.is_finished()
                    && opened_by(&status.running.plugin, plugin)
            })
            .count()
    }

    /// Whether a conversation `plugin` opened and still has is at work, so that ending it would
    /// cut something short: its `claude` starts, a turn or a background task runs, or it waits
    /// for an answer of the person's. Messages kept for a used-up limit are no work: they wait
    /// for the person to send them again.
    pub(crate) fn is_busy_for(&self, plugin: &str) -> bool {
        self.lives().iter().any(|live| {
            let status = live.runner.status();
            let status = status.borrow();
            let is_at_work = !status.is_linked
                || !status.tasks.is_empty()
                || matches!(
                    status.status.state,
                    ConversationState::Replying
                        | ConversationState::NeedsApproval
                        | ConversationState::NeedsAnswer
                        | ConversationState::NeedsPlanReview
                );
            is_at_work
                && status.ended.is_none()
                && !live.runner.is_finished()
                && opened_by(&status.running.plugin, plugin)
        })
    }

    /// Whether the conversation running in `host` is one a plugin opened that the person took
    /// over: it is theirs, and no closing tab gives it back to the plugin.
    pub(crate) fn is_taken_over_in(&self, host: &str) -> bool {
        self.lives().into_iter().any(|live| {
            live.host.id == host
                && live
                    .runner
                    .status()
                    .borrow()
                    .running
                    .plugin
                    .as_ref()
                    .is_some_and(|launch| launch.is_taken_over)
        })
    }

    /// `chat.end`: `plugin` ends a conversation it opened and still has.
    pub(crate) async fn end_for_plugin(
        &self,
        plugin: &PluginActor,
        chat: &cm_proto::chat::ChatRef,
    ) -> Result<(), ApiError> {
        let live = self.live(&self.resolve(chat))?;
        check_owner(plugin, &live)?;
        tracing::info!(host = %live.host.id, plugin = %plugin.id, "a plugin ended its conversation");
        live.runner.close().await;
        Ok(())
    }

    /// Ends every conversation `plugin` opened and still has, as when it is turned off, removed,
    /// signed out with its member or stopped: none goes on without it, and none comes back by
    /// itself. One the person took over is theirs, and goes on.
    pub(crate) async fn stop_plugin(&self, plugin: &str) {
        self.stop_plugin_where(plugin, |_| true).await;
    }

    /// Ends the conversations of `plugin` in a folder no longer among `folders`.
    pub(crate) async fn stop_plugin_outside(&self, plugin: &str, folders: &[String]) {
        self.stop_plugin_where(plugin, |host| !is_picked(&host.cwd, folders))
            .await;
    }

    async fn stop_plugin_where(&self, plugin: &str, stops: impl Fn(&Host) -> bool) {
        // A start under way finishes first, so that what it started is among those that end.
        let _starts = self.starts.lock().await;
        let opened: Vec<Arc<Live>> = self
            .lives()
            .into_iter()
            .filter(|live| opened_by(&live.runner.status().borrow().running.plugin, plugin))
            .filter(|live| stops(&live.host))
            .collect();
        for live in opened {
            tracing::info!(host = %live.host.id, plugin, "ended a conversation of a plugin that stopped");
            live.runner.close().await;
        }
    }
}

/// Whether `launch` is `plugin`'s and still its: the person took over none of it.
fn opened_by(launch: &Option<PluginLaunch>, plugin: &str) -> bool {
    launch
        .as_ref()
        .is_some_and(|launch| launch.plugin.id == plugin && !launch.is_taken_over)
}

#[cfg(test)]
#[path = "plugin_chats_tests.rs"]
mod tests;
