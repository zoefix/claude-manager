//! The local `chat.*` methods: each checks what the protocol asks of the caller and passes the
//! request to the chat service. What a connection may do is what its `chat.hello` was given,
//! or, before one, what its kind of client is offered. `chat.desktop`, `chat.desktopCommand`,
//! `chat.ask`, `chat.addFile`, `chat.sendState`, `chat.subSessionModels`,
//! `chat.switchSubSessions`, `chat.promptHistory` and `chat.watch` are for the app (`gui`) only,
//! to avoid accidents rather than as a boundary; fields new to the desktop need `terminal`,
//! which only the app is given.

use std::sync::{Arc, Mutex, PoisonError};

use cm_proto::chat::desktop::{ChatDesktop, ChatDesktopCommand};
use cm_proto::chat::{
    AddChatImage, CHAT_PROTOCOL, Capability, ChatCommand, ChatCommandResult, ChatHello,
    ChatHelloReply, ChatImageAdded, ChatImageChunk, ChatImageQuery, ChatItemsPage, ChatItemsQuery,
    ChatListPage, ChatListQuery, ChatStarted, CloseChat, Compatibility, ItemTextPage,
    ItemTextQuery, MIN_CHAT_PROTOCOL, MarkChatSeen, RequestError, StartChat, ViewerRequest,
};
use cm_proto::chat_desktop::{
    AddChatFile, AskChat, ChatAskAnswer, ChatDesktopQuery, ChatFileAdded, ChatSendQuery,
    ChatSendState, SubSessionModels, SubSessionSwitches,
};
use cm_proto::{ApiError, ClientKind, PluginActor, PromptHistoryPage, PromptHistoryQuery};
use serde_json::Value;

use super::files::{Added, WholeFile};
use super::viewers::{Viewer, next_number};
use crate::daemon::Daemon;
use crate::handlers::instructions::running_account;

/// One request connection's part in the chat: its kind and what its `chat.hello` was given.
pub(crate) struct ChatConnection {
    client: ClientKind,
    number: u64,
    granted: Mutex<Option<Vec<Capability>>>,
    /// The plugin a plugin's connection is.
    plugin: Option<Arc<PluginActor>>,
    /// Cancelled once the run of that plugin has ended.
    plugin_ended: Option<tokio_util::sync::CancellationToken>,
}

/// What a kind of client may be given. Plugins never get full access: the person grants it
/// in the app's own windows only.
pub(crate) fn offered(client: ClientKind) -> Vec<Capability> {
    let mut offered = Capability::V1.to_vec();
    offered.push(Capability::ImageParts);
    match client {
        ClientKind::Gui => {
            offered.extend_from_slice(Capability::DESKTOP);
            offered.push(Capability::Codex);
        }
        ClientKind::Plugin => offered.retain(|capability| *capability != Capability::FullAccess),
        ClientKind::Cli => {}
    }
    offered
}

impl ChatConnection {
    pub(crate) fn new(client: ClientKind) -> Self {
        Self {
            client,
            number: next_number(),
            granted: Mutex::new(None),
            plugin: None,
            plugin_ended: None,
        }
    }

    /// A plugin's connection: it acts as that plugin, never as a window of the app, for as
    /// long as its run lasts (`ended`).
    pub(crate) fn plugin(
        plugin: Arc<PluginActor>,
        ended: tokio_util::sync::CancellationToken,
    ) -> Self {
        Self {
            plugin: Some(plugin),
            plugin_ended: Some(ended),
            ..Self::new(ClientKind::Plugin)
        }
    }

    /// The plugin's run these calls came from has ended.
    fn has_plugin_ended(&self) -> bool {
        self.plugin_ended
            .as_ref()
            .is_some_and(tokio_util::sync::CancellationToken::is_cancelled)
    }

    fn granted(&self) -> Vec<Capability> {
        self.granted
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
            .unwrap_or_else(|| offered(self.client))
    }

    /// The desktop window a command names, or the connection itself; a plugin as itself, and
    /// a plugin's connection that is no plugin's is refused.
    fn viewer(&self, named: Option<&str>) -> Result<Viewer, ApiError> {
        match (&self.plugin, self.client) {
            (Some(plugin), _) if named.is_none() => {
                Ok(Viewer::plugin(Arc::clone(plugin), self.granted()))
            }
            (Some(_), _) => Err(ApiError::invalid_request("viewer is not a window's place")),
            (None, ClientKind::Plugin) => Err(ApiError::internal(
                "Claude Manager could not tell which plugin asked for this; nothing was done",
            )),
            (None, _) => Viewer::desktop(self.number, named, self.granted()),
        }
    }

    fn require_app(&self) -> Result<(), ApiError> {
        if self.client == ClientKind::Gui {
            Ok(())
        } else {
            Err(ApiError::invalid_request(
                "only the app asks this of a conversation",
            ))
        }
    }
}

/// A refused request as `invalid_request`, with the contract's `reason` when it has one.
pub(crate) fn invalid(error: &RequestError) -> ApiError {
    let refused = ApiError::invalid_request(error.to_string());
    match error.reason() {
        Some(reason) => refused.with_param("reason", reason),
        None => refused,
    }
}

pub(crate) fn check(checked: Result<(), RequestError>) -> Result<(), ApiError> {
    checked.map_err(|error| invalid(&error))
}

/// A value's name as the contract writes it.
pub(crate) fn word<T: serde::Serialize>(value: &T) -> String {
    serde_json::to_value(value)
        .ok()
        .and_then(|value| value.as_str().map(str::to_owned))
        .unwrap_or_default()
}

/// Refuses fields the lenient types inside a request would let through, before it is decoded.
pub(crate) fn check_shape(method: &str, params: &Value) -> Result<(), ApiError> {
    let checked = match method {
        "chat.items" => ChatItemsQuery::check_shape(params),
        "chat.itemText" => ItemTextQuery::check_shape(params),
        "chat.image" => ChatImageQuery::check_shape(params),
        "chat.command" => ChatCommand::check_shape(params),
        "chat.seen" => MarkChatSeen::check_shape(params),
        "chat.desktopCommand" => ChatDesktopCommand::check_shape(params),
        "chat.desktop"
        | "chat.ask"
        | "chat.sendState"
        | "chat.subSessionModels"
        | "chat.switchSubSessions"
        | "chat.watch" => CloseChat::check_shape(params),
        _ => Ok(()),
    };
    checked.map_err(|error| ApiError::invalid_request(format!("invalid parameters: {error}")))
}

pub(crate) fn hello(connection: &ChatConnection, hello: ChatHello) -> ChatHelloReply {
    let offered = offered(connection.client);
    let granted: Vec<Capability> = match hello.compatibility() {
        Compatibility::Compatible { .. } => hello
            .capabilities
            .iter()
            .copied()
            .filter(|capability| offered.contains(capability))
            .collect(),
        _ => Vec::new(),
    };
    *connection
        .granted
        .lock()
        .unwrap_or_else(PoisonError::into_inner) = Some(granted.clone());
    ChatHelloReply {
        protocol: CHAT_PROTOCOL,
        min_protocol: MIN_CHAT_PROTOCOL,
        capabilities: granted,
        viewer: None,
    }
}

pub(crate) async fn list(daemon: &Daemon, query: ChatListQuery) -> Result<ChatListPage, ApiError> {
    daemon.chat.list(query).await
}

pub(crate) async fn items(
    daemon: &Daemon,
    connection: &ChatConnection,
    query: ChatItemsQuery,
) -> Result<ChatItemsPage, ApiError> {
    daemon.chat.items(&connection.viewer(None)?, query).await
}

pub(crate) async fn item_text(
    daemon: &Daemon,
    connection: &ChatConnection,
    query: ItemTextQuery,
) -> Result<ItemTextPage, ApiError> {
    daemon
        .chat
        .item_text(&connection.viewer(None)?, query)
        .await
}

pub(crate) async fn image(
    daemon: &Daemon,
    query: ChatImageQuery,
) -> Result<ChatImageChunk, ApiError> {
    daemon.chat.image(query).await
}

pub(crate) fn add_image(
    daemon: &Daemon,
    connection: &ChatConnection,
    image: &AddChatImage,
) -> Result<ChatImageAdded, ApiError> {
    daemon.chat.add_image(&connection.viewer(None)?, image)
}

/// `chat.addFile`, for the app only: takes a file for a message, or a part of one, and writes it
/// into the account's Linux once whole. The account must be running; it is never started.
pub(crate) async fn add_file(
    daemon: &Daemon,
    connection: &ChatConnection,
    file: AddChatFile,
) -> Result<ChatFileAdded, ApiError> {
    connection.require_app()?;
    // Before any part is held: nothing is taken for a Linux that could not have it.
    let account = running_account(daemon, &file.instance.to_string()).await?;
    match daemon.chat.files.add(&file)? {
        Added::More { id, next } => Ok(ChatFileAdded {
            id,
            next: Some(next),
            path: None,
        }),
        Added::Whole(file) => {
            let WholeFile {
                id,
                name,
                content,
                room: _room,
            } = file;
            let path = account.save_attachment(&id, &name, content.into()).await?;
            Ok(ChatFileAdded {
                id,
                next: None,
                path: Some(path),
            })
        }
    }
}

pub(crate) async fn start(
    daemon: &Daemon,
    connection: &ChatConnection,
    start: StartChat,
) -> Result<ChatStarted, ApiError> {
    let viewer = connection.viewer(None)?;
    if let Some(plugin) = viewer.as_plugin() {
        plugin_may_start(daemon, plugin, &start).await?;
    }
    let started = daemon.chat.start(&viewer, start).await?;
    // The plugin stopped while its start went on: what it started ends with it, and nothing a
    // later run of it opened.
    if let Some(plugin) = viewer.as_plugin()
        && connection.has_plugin_ended()
    {
        // Already ended with the plugin's other conversations, or the person's by now.
        let _ = daemon.chat.end_for_plugin(plugin, &started.chat).await;
        return Err(ApiError::new(
            cm_proto::ErrorCode::Unavailable,
            "the plugin stopped while its conversation started; the conversation was ended",
        ));
    }
    Ok(started)
}

/// What a plugin's start needs of the account first: a folder the person picked for it (the
/// folder as it truly is, links followed), and a Claude Code its limits were tried on.
async fn plugin_may_start(
    daemon: &Daemon,
    plugin: &PluginActor,
    start: &StartChat,
) -> Result<(), ApiError> {
    let (instance, handle) = crate::resolve::handle(daemon, &start.instance.to_string()).await?;
    let cwd = crate::handlers::folders::require_shared(daemon, &instance, &start.folder).await?;
    let picked = crate::plugins::install::handlers::folders_of(daemon, &plugin.id);
    if !super::plugin_chats::is_picked(&cwd, &picked) {
        return Err(ApiError::invalid_request(
            "the person has not picked this folder for the plugin's conversations",
        )
        .with_param("reason", "folder_not_picked")
        .with_param("field", "folder"));
    }
    let known = handle
        .status()
        .claude_code
        .and_then(|code| code.version)
        .and_then(|version| cm_model::ClaudeVersion::read(&version).ok())
        .or(instance.claude_version);
    if known.is_some_and(|version| version < cm_model::ClaudeVersion::PLUGIN_CHATS) {
        return Err(ApiError::new(
            cm_proto::ErrorCode::ClaudeVersionTooOld,
            format!(
                "a plugin's conversation needs Claude Code {} or newer in this account",
                cm_model::ClaudeVersion::PLUGIN_CHATS
            ),
        )
        .with_param("minimum", cm_model::ClaudeVersion::PLUGIN_CHATS.to_string()));
    }
    Ok(())
}

pub(crate) async fn command(
    daemon: &Daemon,
    connection: &ChatConnection,
    command: ChatCommand,
) -> Result<ChatCommandResult, ApiError> {
    let viewer = connection.viewer(command.viewer.as_deref())?;
    daemon.chat.command(&viewer, command).await
}

/// `chat.end`: a plugin ends a conversation it still has; nobody else asks it so.
pub(crate) async fn end(
    daemon: &Daemon,
    connection: &ChatConnection,
    end: cm_proto::chat::EndChat,
) -> Result<(), ApiError> {
    let viewer = connection.viewer(None)?;
    let Some(plugin) = viewer.as_plugin() else {
        return Err(ApiError::invalid_request(
            "only a plugin ends a conversation this way; the app ends its tab's host",
        ));
    };
    daemon.chat.end_for_plugin(plugin, &end.chat).await
}

pub(crate) async fn seen(daemon: &Daemon, seen: MarkChatSeen) -> Result<(), ApiError> {
    check(seen.validate())?;
    daemon.chat.seen(&seen.chat).await
}

pub(crate) async fn desktop(
    daemon: &Daemon,
    connection: &ChatConnection,
    query: ChatDesktopQuery,
) -> Result<ChatDesktop, ApiError> {
    connection.require_app()?;
    check(query.validate())?;
    daemon
        .chat
        .desktop(&connection.viewer(None)?, &query.chat)
        .await
}

/// `chat.sendState`: what became of a message whose answer the app's window never heard.
pub(crate) async fn send_state(
    daemon: &Daemon,
    connection: &ChatConnection,
    query: ChatSendQuery,
) -> Result<ChatSendState, ApiError> {
    connection.require_app()?;
    check(query.validate())?;
    daemon.chat.send_state(&query.chat, query.key).await
}

/// `chat.subSessionModels`, for the app's model menu only.
pub(crate) async fn sub_session_models(
    daemon: &Daemon,
    connection: &ChatConnection,
    query: ChatDesktopQuery,
) -> Result<SubSessionModels, ApiError> {
    connection.require_app()?;
    check(query.validate())?;
    daemon.chat.sub_session_models(&query.chat).await
}

/// `chat.switchSubSessions`: the person asks for it in the app's model menu, and nobody else can.
pub(crate) async fn switch_sub_sessions(
    daemon: &Daemon,
    connection: &ChatConnection,
    query: ChatDesktopQuery,
) -> Result<SubSessionSwitches, ApiError> {
    connection.require_app()?;
    check(query.validate())?;
    daemon.chat.switch_sub_sessions(&query.chat).await
}

/// `chat.runningTasks`, for the app's sidebar only.
pub(crate) fn running_tasks(
    daemon: &Daemon,
    connection: &ChatConnection,
    query: &cm_proto::RunningTasksQuery,
) -> Result<Vec<cm_proto::ChatRunningTasks>, ApiError> {
    connection.require_app()?;
    Ok(daemon.chat.running_tasks(query.instance))
}

/// `chat.promptHistory`, for the app's message box only. The account must be running; it is
/// never started.
pub(crate) async fn prompt_history(
    daemon: &Daemon,
    connection: &ChatConnection,
    query: PromptHistoryQuery,
) -> Result<PromptHistoryPage, ApiError> {
    connection.require_app()?;
    check(query.validate())?;
    let linux = running_account(daemon, &query.instance.to_string()).await?;
    super::prompt_history::page(
        &linux,
        &query.folder,
        query.session.as_deref(),
        query.after.as_deref(),
    )
    .await
}

pub(crate) async fn desktop_command(
    daemon: &Daemon,
    connection: &ChatConnection,
    command: ChatDesktopCommand,
) -> Result<(), ApiError> {
    connection.require_app()?;
    daemon
        .chat
        .desktop_command(&connection.viewer(None)?, command)
        .await
}

pub(crate) async fn ask(
    daemon: &Daemon,
    connection: &ChatConnection,
    ask: AskChat,
) -> Result<ChatAskAnswer, ApiError> {
    connection.require_app()?;
    daemon.chat.ask(&connection.viewer(None)?, ask).await
}
