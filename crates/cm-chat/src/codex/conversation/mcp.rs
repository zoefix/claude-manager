//! The conversation's MCP servers as the desktop's panel lists them, and its button that
//! connects them again.
//!
//! The official server tells how each of them starts. Nobody tells that one ended since or is
//! turned off, what ran before this connection, and how many tools there are: the engine asks
//! while somebody looks. One server, by its name, is answered at once from what the conversation
//! has. Asked for all of them, the official one also dials each that does not run, however long
//! that takes: this is for the names nobody told.

use std::collections::{BTreeMap, BTreeSet};

use cm_chat_proto::desktop::{
    DesktopMcpServer, DesktopMcpStatus, DesktopOutcomeAction, DesktopOutcomeResult,
};
use cm_chat_proto::limits::encoded_len;
use cm_chat_proto::{ChatCommandResult, Timestamp};
use serde_json::{Map, Value, json};

use super::CodexConversation;
use super::desktop::{reason_in, reason_of};
use super::lines::Ask;
use super::timers::Purpose;
use crate::codex::usage::{listed_server, mcp_server_of, server_name};
use crate::codex::wire::list;
use crate::conversation::CommandOutcome;

/// Servers shown.
const MAX_SERVERS: usize = 200;
/// What the button names for every server that needs it.
const ALL: &str = "all";
/// The panel asks every few seconds. One that runs is looked at this often: the answer has all
/// of its tools in it.
const LOOK_EVERY_MS: i64 = 30_000;
/// How soon all of them are asked for once more.
const LIST_AGAIN_MS: i64 = 10_000;
/// While a turn runs the official server loads none of them anew. What becomes of them after
/// this is told still.
const RECONNECT_WAIT_MS: u64 = 60_000;

#[derive(Debug, Default)]
pub(super) struct Servers {
    /// As last heard, one of each name.
    shown: Vec<DesktopMcpServer>,
    /// When each was last asked for by its name, or began to start. One that was heard of since
    /// is not in it: the next look asks for it.
    looked_at: BTreeMap<String, Timestamp>,
    /// All of them were listed, and nothing was heard of any since.
    is_listed: bool,
    asked_for_all_at: Option<Timestamp>,
    /// How often the official server answered that it loads them anew, or does not.
    loads: u32,
    reconnects: Vec<Reconnect>,
}

/// The button was pressed, and what came of it is not known yet.
#[derive(Debug)]
struct Reconnect {
    key: String,
    /// The servers of whom it is not known yet.
    waits_for: BTreeSet<String>,
    /// [`Servers::loads`] with this one. What was asked earlier says how a server stood before.
    loaded: Option<u32>,
    has_failed: bool,
    reason: Option<String>,
}

fn is_past(at: Option<&Timestamp>, wait_ms: i64, now: Timestamp) -> bool {
    at.is_none_or(|at| now.as_millisecond() - at.as_millisecond() >= wait_ms)
}

impl Servers {
    pub(super) fn bytes(&self) -> usize {
        encoded_len(&self.shown).unwrap_or(0)
    }

    /// None while nothing is known of them.
    pub(super) fn view(&self) -> Option<Vec<DesktopMcpServer>> {
        (self.is_listed || !self.shown.is_empty()).then(|| self.shown.clone())
    }

    fn get(&self, name: &str) -> Option<&DesktopMcpServer> {
        self.shown.iter().find(|server| server.name == name)
    }

    fn names(&self, is_wanted: impl Fn(&DesktopMcpServer) -> bool) -> Vec<String> {
        let wanted = self.shown.iter().filter(|server| is_wanted(server));
        wanted.map(|server| server.name.clone()).collect()
    }

    /// Those to ask for by their names now that somebody looks. One that failed or is turned off
    /// stays so until it is heard of again.
    fn due(&self, now: Timestamp) -> Vec<String> {
        self.names(|server| {
            let looked_at = self.looked_at.get(&server.name);
            let may_change = matches!(
                server.status,
                DesktopMcpStatus::Connected | DesktopMcpStatus::Pending | DesktopMcpStatus::Unknown
            );
            looked_at.is_none() || (may_change && is_past(looked_at, LOOK_EVERY_MS, now))
        })
    }

    /// Whether to ask for all of them now. One that still starts would be started twice.
    fn is_list_due(&self, now: Timestamp) -> bool {
        let is_starting = |server: &DesktopMcpServer| server.status == DesktopMcpStatus::Pending;
        !self.is_listed
            && !self.shown.iter().any(is_starting)
            && is_past(self.asked_for_all_at.as_ref(), LIST_AGAIN_MS, now)
    }

    /// Puts `server` in the place of the one of its name; whether that shows.
    fn put(&mut self, server: DesktopMcpServer) -> bool {
        let known = self.shown.iter().position(|one| one.name == server.name);
        match known {
            Some(at) if self.shown[at] == server => return false,
            Some(at) => self.shown[at] = server,
            None if self.shown.len() < MAX_SERVERS => self.shown.push(server),
            None => return false,
        }
        true
    }

    /// The same with one that was asked for. Why it failed was told in better words as it did.
    fn put_listed(&mut self, mut server: DesktopMcpServer) -> bool {
        let known = self.get(&server.name);
        let known = known.filter(|known| known.status == server.status);
        if let Some(known) = known.filter(|known| !known.error.is_empty()) {
            server.error.clone_from(&known.error);
        }
        self.put(server)
    }

    fn remove(&mut self, name: &str) -> bool {
        let before = self.shown.len();
        self.shown.retain(|server| server.name != name);
        self.looked_at.remove(name);
        self.shown.len() < before
    }

    /// There may be others by now, and any may stand otherwise.
    fn doubt_all(&mut self) {
        self.loads += 1;
        self.is_listed = false;
        self.asked_for_all_at = None;
        self.looked_at.clear();
    }

    /// What came of `name`, by what was asked or told after `loads`: why it is not connected, if
    /// so.
    fn settle(&mut self, name: &str, loads: u32, outcome: Result<(), Option<String>>) {
        for reconnect in &mut self.reconnects {
            let is_after = reconnect.loaded.is_some_and(|loaded| loaded <= loads);
            if !is_after || !reconnect.waits_for.remove(name) {
                continue;
            }
            if let Err(reason) = &outcome {
                reconnect.has_failed = true;
                if reason.is_some() {
                    reconnect.reason.clone_from(reason);
                }
            }
        }
    }

    /// The same, by how it stands now. One that starts still says nothing yet.
    fn settle_as_shown(&mut self, name: &str, loads: u32) {
        let outcome = match self.get(name) {
            None => Err(None),
            Some(server) => match server.status {
                DesktopMcpStatus::Connected => Ok(()),
                DesktopMcpStatus::Pending | DesktopMcpStatus::Unknown => return,
                _ => Err(reason_of(&server.error)),
            },
        };
        self.settle(name, loads, outcome);
    }
}

impl CodexConversation {
    /// Somebody looks at the servers, and says so every few seconds.
    pub(super) fn look_at_servers(&mut self) {
        for name in self.desktop.servers.due(self.now) {
            self.ask_for_server(&name);
        }
        let ask = Ask::McpServers(self.desktop.servers.loads);
        if self.desktop.servers.is_list_due(self.now) && !self.is_asking(&ask) {
            self.desktop.servers.asked_for_all_at = Some(self.now);
            let about = self.about_servers();
            self.ask("mcpServerStatus/list", about, ask);
        }
    }

    fn is_asking(&self, ask: &Ask) -> bool {
        self.asks.values().any(|asked| asked == ask)
    }

    fn about_servers(&self) -> Map<String, Value> {
        Map::from_iter([
            ("threadId".to_owned(), json!(self.main)),
            ("detail".to_owned(), json!("toolsAndAuthOnly")),
        ])
    }

    /// Once at a time: a turn may hold the answer back, which says how it stands by then.
    fn ask_for_server(&mut self, name: &str) {
        let ask = Ask::McpServer {
            name: name.to_owned(),
            loads: self.desktop.servers.loads,
        };
        if self.is_asking(&ask) {
            return;
        }
        let looked_at = &mut self.desktop.servers.looked_at;
        looked_at.insert(name.to_owned(), self.now);
        let mut about = self.about_servers();
        about.insert("serverName".to_owned(), json!(name));
        self.ask("mcpServerStatus/list", about, ask);
    }

    /// `mcpServer/startupStatus/updated`.
    pub(super) fn on_mcp_server(&mut self, params: &Value) {
        let Some(mut server) = mcp_server_of(params) else {
            return;
        };
        let name = server.name.clone();
        let servers = &mut self.desktop.servers;
        // Only an answer has these. The next look brings the number of tools up to date.
        if let Some(known) = servers.get(&name) {
            server.source = known.source;
            server.tools = known.tools;
        }
        if server.status != DesktopMcpStatus::Connected {
            server.tools = None;
        }
        if server.status == DesktopMcpStatus::Pending {
            servers.looked_at.insert(name.clone(), self.now);
        } else {
            servers.looked_at.remove(&name);
        }
        // Another conversation may have had all of them loaded anew: one that is gone since, or
        // turned off, is not told.
        servers.is_listed = false;
        if servers.put(server) {
            self.desktop.revision += 1;
        }
        let loads = self.desktop.servers.loads;
        self.desktop.servers.settle_as_shown(&name, loads);
        self.end_reconnects();
    }

    /// How the server called `name` stands, as it was asked for.
    pub(super) fn on_server_read(
        &mut self,
        name: &str,
        loads: u32,
        outcome: Result<&Value, &Value>,
    ) {
        let servers = &mut self.desktop.servers;
        match outcome {
            Ok(answer) => {
                let is_it = |entry: &&Value| server_name(entry).as_deref() == Some(name);
                let is_changed = match list(answer, "data").iter().find(is_it) {
                    Some(entry) => match listed_server(entry) {
                        Some(server) => servers.put_listed(server),
                        None => return,
                    },
                    // The conversation does not have it any more.
                    None => servers.remove(name),
                };
                servers.settle_as_shown(name, loads);
                if is_changed {
                    self.desktop.revision += 1;
                }
            }
            Err(error) => servers.settle(name, loads, Err(reason_in(error))),
        }
        self.end_reconnects();
    }

    /// Every server there is. The answer may have taken long: one that it tells otherwise than
    /// was heard is asked for by its name, and so is one that the settings alone have by now, or
    /// the conversation alone.
    pub(super) fn on_servers_listed(&mut self, loads: u32, outcome: Result<&Value, &Value>) {
        // The settings cannot be read. Whoever goes on looking has it asked for again.
        let Ok(answer) = outcome else {
            return;
        };
        let servers = &mut self.desktop.servers;
        let mut unlisted: BTreeSet<String> = servers.names(|_| true).into_iter().collect();
        let mut doubtful = Vec::new();
        for entry in list(answer, "data") {
            let Some(name) = server_name(entry) else {
                continue;
            };
            unlisted.remove(&name);
            let known = servers.get(&name).map(|server| server.status);
            match listed_server(entry) {
                Some(listed) if known.is_none() => {
                    servers.looked_at.insert(name, self.now);
                    servers.put(listed);
                }
                Some(listed) if known == Some(listed.status) => {}
                _ => doubtful.push(name),
            }
        }
        servers.is_listed = loads == servers.loads;
        self.desktop.revision += 1;
        for name in doubtful.iter().chain(&unlisted) {
            self.ask_for_server(name);
        }
    }

    pub(super) fn reconnect_mcp(&mut self, key: &str, server: String) -> CommandOutcome {
        let needs_it = |server: &DesktopMcpServer| {
            matches!(
                server.status,
                DesktopMcpStatus::Failed | DesktopMcpStatus::NeedsAuth
            )
        };
        let wanted = if server == ALL {
            self.desktop.servers.names(needs_it)
        } else {
            vec![server]
        };
        self.desktop.servers.reconnects.push(Reconnect {
            key: key.to_owned(),
            waits_for: wanted.into_iter().collect(),
            loaded: None,
            has_failed: false,
            reason: None,
        });
        let ask = Ask::ReloadMcp(key.to_owned());
        self.ask("config/mcpServer/reload", Map::new(), ask);
        self.start_timer(Purpose::Reconnect(key.to_owned()), RECONNECT_WAIT_MS);
        Ok(ChatCommandResult::Done)
    }

    /// One conversation with settings that cannot be read has the official server refuse, though
    /// it starts again what ended in the others. So each server says how it stands.
    pub(super) fn on_mcp_reloaded(&mut self, key: &str, outcome: Result<&Value, &Value>) {
        let servers = &mut self.desktop.servers;
        servers.doubt_all();
        let mut reconnects = servers.reconnects.iter_mut();
        let Some(reconnect) = reconnects.find(|reconnect| reconnect.key == key) else {
            return;
        };
        reconnect.loaded = Some(servers.loads);
        if let Err(error) = outcome {
            reconnect.has_failed = reconnect.waits_for.is_empty();
            reconnect.reason = reason_in(error);
        }
        for name in reconnect.waits_for.clone() {
            self.ask_for_server(&name);
        }
        self.end_reconnects();
    }

    /// Tells what came of each reconnect that waits for nothing more.
    fn end_reconnects(&mut self) {
        let is_over = |one: &mut Reconnect| one.loaded.is_some() && one.waits_for.is_empty();
        let reconnects = &mut self.desktop.servers.reconnects;
        let over: Vec<Reconnect> = reconnects.extract_if(.., is_over).collect();
        for reconnect in over {
            let result = if reconnect.has_failed {
                DesktopOutcomeResult::Failed
            } else {
                DesktopOutcomeResult::Done
            };
            let reason = reconnect.reason.filter(|_| reconnect.has_failed);
            self.reconnect_came_to(reconnect.key, result, reason);
        }
    }

    /// Whatever comes of it after this is told in its place.
    pub(super) fn reconnect_timed_out(&mut self, key: String) {
        self.reconnect_came_to(key, DesktopOutcomeResult::Unconfirmed, None);
    }

    fn reconnect_came_to(
        &mut self,
        key: String,
        result: DesktopOutcomeResult,
        reason: Option<String>,
    ) {
        self.timers.cancel(&Purpose::Reconnect(key.clone()));
        let action = DesktopOutcomeAction::ReconnectMcp;
        self.desktop.tell(key, action, result, reason);
    }

    /// The connection is gone. What was asked over it is never answered, and the next one tells
    /// nothing of servers that run by then.
    pub(super) fn servers_out_of_reach(&mut self) {
        let servers = &mut self.desktop.servers;
        servers.doubt_all();
        for reconnect in std::mem::take(&mut servers.reconnects) {
            self.reconnect_came_to(reconnect.key, DesktopOutcomeResult::Failed, None);
        }
    }
}
