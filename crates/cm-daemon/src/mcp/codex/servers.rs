//! What a conversation with Codex is opened with: the servers Claude Code gets in the same
//! folder, as far as the person's own settings of Codex leave them their names. How long one
//! waits for them, and what becomes of one that does not get them, is as with Claude Code
//! (`crate::mcp::session`).

use std::collections::BTreeSet;
use std::sync::Arc;

use async_trait::async_trait;
use cm_model::InstanceId;
use cm_proto::ApiError;
use serde_json::{Map, Value, json};

use super::spelling::{self, Of};
use super::theirs::{GRACE, Theirs};
use super::{ConversationServers, ConversationToken, Given, Opening, own};
use crate::chat::runners::OwnServer;
use crate::codex::CodexAccounts;
use crate::mcp::catalog::Place;
use crate::mcp::offer::bridged;
use crate::mcp::session::{NoTools, Steps, TOO_LONG, Tries};
use crate::mcp::{AccountBridge, McpHost, SessionTools, builtin_sessions, project_folder};

/// The first turn of a conversation goes without the servers that take longer to start than
/// this. Those that fail at once hold up nothing.
const GRACE_MS: u64 = 10_000;
/// The same of one the daemon runs itself, which can do nothing without the crew's tools.
const OWN_GRACE_MS: u64 = 30_000;

/// The way to an account's Linux, while it runs.
type Bridges = Box<dyn Fn(InstanceId) -> Option<Arc<AccountBridge>> + Send + Sync>;

/// Gives the conversations of every account their servers.
pub(crate) struct Servers {
    mcp: Arc<McpHost>,
    accounts: Arc<dyn CodexAccounts>,
    bridges: Bridges,
}

impl Servers {
    pub(crate) fn new(
        mcp: Arc<McpHost>,
        accounts: Arc<dyn CodexAccounts>,
        bridges: Bridges,
    ) -> Self {
        Self {
            mcp,
            accounts,
            bridges,
        }
    }

    /// Whether Codex's server has the conversation open with something of it at work, or as it
    /// just was. Programs of its servers that ended meanwhile then start again.
    async fn is_kept(&self, opening: &Opening<'_>) -> bool {
        let Some(thread) = opening.thread else {
            return false;
        };
        // One it does not have open is `notLoaded`; one it never heard of is refused.
        let read = json!({ "threadId": thread });
        let Ok(read) = self.call(opening, "thread/read", read).await else {
            return false;
        };
        let is_kept = match status(&read["thread"]) {
            Some("active") => true,
            Some("idle") => opening.is_rejoined || self.is_at_work(opening, thread).await,
            _ => false,
        };
        if is_kept
            && let Err(error) = self
                .call(opening, "config/mcpServer/reload", json!({}))
                .await
        {
            tracing::debug!(instance = %opening.account, code = %error.code, "Codex did not look at its MCP servers again");
        }
        is_kept
    }

    /// Whether commands that `thread` left running still do, or subagents of it.
    async fn is_at_work(&self, opening: &Opening<'_>, thread: &str) -> bool {
        let commands = json!({ "threadId": thread });
        let subagents = json!({ "ancestorThreadId": thread, "limit": 100 });
        let (commands, subagents) = tokio::join!(
            self.call(opening, "thread/backgroundTerminals/list", commands),
            self.call(opening, "thread/list", subagents),
        );
        !listed(commands).is_empty()
            || listed(subagents)
                .iter()
                .any(|one| status(one) == Some("active"))
    }

    async fn call(
        &self,
        opening: &Opening<'_>,
        method: &str,
        params: Value,
    ) -> Result<Value, ApiError> {
        self.accounts.call(opening.account, method, params).await
    }

    /// What it is given; where the server keeps it, only should it be opened afresh after all.
    async fn settings(
        &self,
        opening: &Opening<'_>,
        is_kept: bool,
        steps: &mut Steps,
    ) -> Result<Map<String, Value>, String> {
        let mut settings = Map::new();
        // The account is gone: its relay does not open either.
        let Some(bridge) = (self.bridges)(opening.account) else {
            return Ok(settings);
        };
        if !is_kept {
            steps.next("hub");
            // Nothing reaches a server without it.
            let _ = bridge.hub_runs().wait_for(|runs| *runs).await;
        }
        steps.next("theirs");
        let theirs = self.theirs(opening).await;
        steps.next("settings");
        let loaded = self
            .mcp
            .load(true)
            .await
            .map_err(|error| format!("cannot read the MCP settings: {}", error.code))?;
        steps.next("folder");
        let folder = opening.folder.to_owned();
        let project = tokio::task::spawn_blocking(move || project_folder(&folder))
            .await
            .map_err(|_| "cannot look at the conversation's folder".to_owned())?;
        steps.next("servers");
        let place = Place {
            cwd: opening.folder,
            project: &project,
        };
        let taken: BTreeSet<String> = theirs.own.keys().cloned().collect();
        let tools = SessionTools {
            task: matches!(opening.own, Some(OwnServer::Member(_))).then_some(own::TASK),
            lead: matches!(opening.own, Some(OwnServer::Lead(_))).then_some(own::LEAD),
            developer: true,
        };
        let mut offer = self
            .mcp
            .offer(&bridge, &loaded, Some(place), &taken, tools)
            .await;
        // Claude's plugin gives its conversations these itself. A server of the person's own
        // keeps its name.
        let name = builtin_sessions::NAME;
        let has_sessions = opening.own.is_none()
            && self.mcp.chats.get().is_some()
            && !offer.entries.contains_key(name)
            && !taken.contains(name);
        if has_sessions {
            let entry = bridged(own::SESSIONS);
            offer.entries.insert(name.to_owned(), entry);
            offer.allowed.push(builtin_sessions::ALLOW_RULE);
        }
        let of = Of {
            cwd: opening.cwd,
            token: opening.token,
        };
        let mut servers = spelling::servers(&offer.entries, &offer.allowed, Some(of));
        theirs.keep_clear(&mut servers);
        if servers.is_empty() {
            return Ok(settings);
        }
        if !theirs.has_grace {
            let grace = match opening.own {
                Some(_) => OWN_GRACE_MS,
                None => GRACE_MS,
            };
            settings.insert(GRACE.to_owned(), json!(grace));
        }
        settings.insert("mcp_servers".to_owned(), Value::Object(servers));
        Ok(settings)
    }

    /// What the person's settings say of servers where the conversation works. Settings Codex
    /// cannot read say nothing here: it opens no conversation with them, and says why.
    async fn theirs(&self, opening: &Opening<'_>) -> Theirs {
        let asked = json!({ "includeLayers": true, "cwd": opening.cwd });
        match self.call(opening, "config/read", asked).await {
            Ok(answer) => Theirs::read(&answer),
            Err(error) => {
                tracing::warn!(instance = %opening.account, code = %error.code, "Codex did not say what its settings are");
                Theirs::default()
            }
        }
    }
}

/// How a conversation the server tells of stands.
fn status(thread: &Value) -> Option<&str> {
    thread.pointer("/status/type")?.as_str()
}

fn listed(answer: Result<Value, ApiError>) -> Vec<Value> {
    let answer = answer.ok();
    match answer.and_then(|mut answer| Some(answer.get_mut("data")?.take())) {
        Some(Value::Array(listed)) => listed,
        _ => Vec::new(),
    }
}

#[async_trait]
impl ConversationServers for Servers {
    fn token(
        &self,
        account: InstanceId,
        session: &str,
        kept: Option<&ConversationToken>,
    ) -> ConversationToken {
        self.mcp.conversations().token(account, session, kept)
    }

    fn named(&self, account: InstanceId, stand_in: &str, session: &str) {
        self.mcp.conversations().named(account, stand_in, session);
    }

    fn opened(&self, token: &ConversationToken, lacks_tools: bool) {
        self.mcp.conversations().opened(token, lacks_tools);
    }

    async fn servers(&self, opening: Opening<'_>) -> Result<Given, NoTools> {
        let (instance, token) = (opening.account, opening.token);
        let known = self.mcp.conversations();
        known.runs_for(token, opening.own);
        let session = known.name(instance, token).unwrap_or_default();
        let is_crews = opening.own.is_some();
        let mut tries = Tries::new(is_crews);
        loop {
            let limit = tries.begin();
            let mut steps = Steps::default();
            let mut is_kept = false;
            let preparing = async {
                steps.next("kept");
                // One of the crew's is rather opened afresh than left without them.
                let is_bare = is_crews && known.lacks_tools(token);
                is_kept = self.is_kept(&opening).await && !is_bare;
                self.settings(&opening, is_kept, &mut steps).await
            };
            let found = tokio::time::timeout_at(limit, preparing)
                .await
                .unwrap_or_else(|_| Err(TOO_LONG.to_owned()));
            steps.end();
            let count = tries.count;
            let settings = match found {
                Ok(settings) => {
                    let servers = settings.get("mcp_servers").and_then(Value::as_object);
                    let servers = servers.map_or(0, Map::len);
                    tracing::info!(%instance, session, is_kept, servers, tries = count, %steps, "gave a conversation with Codex its MCP servers");
                    Some(settings)
                }
                Err(reason) => {
                    tracing::warn!(%instance, session, is_crews, is_kept, tries = count, %steps, reason, "could not get the MCP servers of a conversation with Codex ready");
                    None
                }
            };
            // One that is kept has what it was opened with, whatever could be found now.
            if is_kept || settings.is_some() {
                return Ok(Given {
                    settings: settings.unwrap_or_default(),
                    is_kept,
                    lacks_tools: is_kept && known.lacks_tools(token),
                });
            }
            if !tries.go_on().await {
                let waited_s = tries.waited_s();
                tracing::warn!(%instance, session, is_crews, waited_s, "gave up on the MCP servers of a conversation with Codex");
                return if is_crews {
                    Err(NoTools)
                } else {
                    Ok(Given {
                        lacks_tools: true,
                        ..Given::default()
                    })
                };
            }
        }
    }
}
