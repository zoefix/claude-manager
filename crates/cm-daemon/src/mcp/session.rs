//! What a `claude` session is started with (`docs/mcp.md`): the servers it gets where it works,
//! in a configuration of its own inside its Linux. That file holds all of them, so only what was
//! turned off since is waited for, a moment, to go from the persistent registration
//! (`registration.rs`), which has its own pace and which `claude` reads too.
//!
//! A person's session does not wait long: it opens without them and says so. The crew's own do
//! nothing without their tools, so one of those is not opened before it has them.

use std::fmt;
use std::path::Path;
use std::time::Duration;

use bytes::Bytes;
use cm_instance::{MCP_BRIDGE, guest_path};
use cm_model::{Language, SessionId};
use cm_proto::{ApiError, ErrorCode};
use serde_json::json;
use tokio::time::Instant;

use super::catalog::Place;
use super::pipe::{GuestPipe, Launcher, ToGuest};
use super::vm::{SESSION_LIMIT, SessionPlace};
use super::{
    AccountBridge, McpHost, SessionMcp, SessionTools, config, project_folder, registration,
    shared_folders,
};
use crate::runtime::SessionOutput;

/// How long a person's session may wait.
const PERSON_LIMIT: Duration = Duration::from_secs(30);
/// How long one of the crew's own may: nobody sits in front of it.
pub(crate) const CREW_LIMIT: Duration = Duration::from_secs(90);
/// What hangs is started anew after this long.
const TRY_LIMIT: Duration = Duration::from_secs(30);
const PAUSE: Duration = Duration::from_secs(2);
/// What fails at once most likely fails again: a person does not wait for more.
const PERSON_TRIES: u32 = 3;
const MAX_CONFIG_PATH: usize = 4096;

/// What a crew's session that was not opened says; its retry knows it by this.
pub(crate) const TOOLS_LATE: &str =
    "Claude Manager's tools took too long to get ready in the account's Linux";
/// Why a try failed that had to be given up.
pub(super) const TOO_LONG: &str = "it took too long";
const REASON: &str = "reason";
const REASON_TOOLS: &str = "tools_not_ready";

/// A session's servers did not get ready in time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct NoTools;

pub(crate) fn tools_late() -> ApiError {
    ApiError::new(ErrorCode::Busy, TOOLS_LATE).with_param(REASON, REASON_TOOLS)
}

pub(crate) fn is_tools_late(error: &ApiError) -> bool {
    error.code == ErrorCode::Busy && error.param(REASON) == Some(REASON_TOOLS)
}

/// What the terminal of a session that opened without them shows above its program; a
/// conversation's page says it itself.
pub(crate) fn no_tools(language: Language, has_terminal: bool) -> SessionOutput {
    let words = match language {
        Language::En => {
            "This computer was too busy to connect this session to Claude Manager's tools. Close \
             it and open it again to connect them."
        }
        Language::ZhTw => {
            "電腦太忙，這段對話沒接上 Claude Manager 的工具。關掉這段再打開，就會接上。"
        }
        Language::ZhCn => {
            "电脑太忙，这段对话没接上 Claude Manager 的工具。关掉这段再打开，就会接上。"
        }
        Language::Ja => {
            "コンピュータの負荷が高く、この会話は Claude Manager のツールに接続できませんでした。\
             いったん閉じて開き直すと接続されます。"
        }
    };
    if has_terminal {
        SessionOutput::Stdout(Bytes::from(format!("{words}\r\n")))
    } else {
        SessionOutput::Stderr(Bytes::from(format!("{words}\n")))
    }
}

impl SessionTools<'_> {
    /// Whether the session is a task's or a goal's, which does its work through them.
    pub(crate) fn is_crews(&self) -> bool {
        self.task.is_some() || self.lead.is_some()
    }
}

/// How often, and until when, a session's servers are tried to be got ready: alike for Claude
/// Code's and for Codex's.
pub(super) struct Tries {
    is_crews: bool,
    began: Instant,
    until: Instant,
    pub(super) count: u32,
}

impl Tries {
    pub(super) fn new(is_crews: bool) -> Self {
        let began = Instant::now();
        let limit = if is_crews { CREW_LIMIT } else { PERSON_LIMIT };
        Self {
            is_crews,
            began,
            until: began + limit,
            count: 0,
        }
    }

    /// Begins the next one, which has until then.
    pub(super) fn begin(&mut self) -> Instant {
        self.count += 1;
        self.until.min(Instant::now() + TRY_LIMIT)
    }

    /// Whether there is another one after one that failed, which then begins a little later.
    pub(super) async fn go_on(&self) -> bool {
        let is_enough = !self.is_crews && self.count == PERSON_TRIES;
        if is_enough || Instant::now() + PAUSE >= self.until {
            return false;
        }
        tokio::time::sleep(PAUSE).await;
        true
    }

    pub(super) fn waited_s(&self) -> u64 {
        self.began.elapsed().as_secs()
    }
}

/// How long each step took, for the log.
#[derive(Debug, Default)]
pub(super) struct Steps {
    done: Vec<(&'static str, Duration)>,
    now: Option<(&'static str, Instant)>,
}

impl Steps {
    pub(super) fn next(&mut self, step: &'static str) {
        self.end();
        self.now = Some((step, Instant::now()));
    }

    pub(super) fn end(&mut self) {
        if let Some((step, since)) = self.now.take() {
            self.done.push((step, since.elapsed()));
        }
    }
}

impl fmt::Display for Steps {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, (step, took)) in self.done.iter().enumerate() {
            let comma = if index == 0 { "" } else { ", " };
            write!(formatter, "{comma}{step} {:.2}s", took.as_secs_f64())?;
        }
        Ok(())
    }
}

impl McpHost {
    /// Gets the servers of `session` ready, working in `cwd` (a path on this computer) in
    /// `bridge`'s account: `None` when there are none to give.
    pub(crate) async fn prepare_session(
        &self,
        bridge: &AccountBridge,
        launcher: &dyn Launcher,
        session: SessionId,
        cwd: &Path,
        tools: SessionTools<'_>,
    ) -> Result<Option<SessionMcp>, NoTools> {
        let instance = bridge.instance;
        let is_crews = tools.is_crews();
        let name = format!("session-{session}");
        let mut hub = bridge.hub_runs();
        let mut tries = Tries::new(is_crews);
        loop {
            let limit = tries.begin();
            let mut steps = Steps::default();
            let preparing = async {
                steps.next("hub");
                // Nothing reaches a server without it.
                let _ = hub.wait_for(|runs| *runs).await;
                self.write_session(bridge, launcher, cwd, &name, tools, &mut steps)
                    .await
            };
            let found = tokio::time::timeout_at(limit, preparing)
                .await
                .unwrap_or_else(|_| Err(TOO_LONG.to_owned()));
            steps.end();
            let count = tries.count;
            match found {
                Ok(config) => {
                    let servers = config.as_ref().map_or(0, |config| config.servers);
                    tracing::info!(%instance, %session, servers, tries = count, %steps, "registered MCP servers for a session");
                    return Ok(config);
                }
                Err(reason) => {
                    tracing::warn!(%instance, %session, is_crews, tries = count, %steps, reason, "could not get a session's MCP servers ready");
                }
            }
            if !tries.go_on().await {
                let waited_s = tries.waited_s();
                tracing::warn!(%instance, %session, is_crews, waited_s, "gave up on a session's MCP servers");
                return Err(NoTools);
            }
        }
    }

    async fn write_session(
        &self,
        bridge: &AccountBridge,
        launcher: &dyn Launcher,
        cwd: &Path,
        name: &str,
        tools: SessionTools<'_>,
        steps: &mut Steps,
    ) -> Result<Option<SessionMcp>, String> {
        let instance = bridge.instance;
        steps.next("settings");
        let loaded = self
            .load(true)
            .await
            .map_err(|error| format!("cannot read the MCP settings: {}", error.code))?;
        // No older than what was loaded.
        let revision = *self.changes().borrow();
        steps.next("folder");
        let shared = shared_folders(&loaded.folders, instance);
        let folder = cwd.to_owned();
        let (loaded, shared, project, offered) = tokio::task::spawn_blocking(move || {
            let project = project_folder(&folder);
            let offered = registration::offered_above(&loaded.catalog, instance, &shared, &folder);
            (loaded, shared, project, offered)
        })
        .await
        .map_err(|_| "cannot look at the session's folder".to_owned())?;
        let (Some(guest_cwd), Some(guest_project)) = (guest_path(cwd), guest_path(&project)) else {
            return Err("the session's folder has no Linux path".to_owned());
        };
        steps.next("names");
        let place = SessionPlace {
            cwd: &guest_cwd,
            project: &guest_project,
            offered: &offered,
        };
        let (taken, registered) = tokio::join!(
            self.session_vm_names(bridge, launcher, &place),
            tokio::time::timeout(SESSION_LIMIT, bridge.registers(revision)),
        );
        let taken = taken.map_err(|error| {
            format!(
                "cannot read the MCP servers set up in Linux: {}",
                error.code
            )
        })?;
        steps.next("servers");
        let place = Place {
            cwd,
            project: &project,
        };
        let mut offer = self
            .offer(bridge, &loaded, Some(place), &taken, tools)
            .await;
        if registered.is_err() {
            // Of two with one name `claude` takes this file's, which the bridge refuses.
            let mut hidden = 0;
            for server in loaded.catalog.turned_off(instance, place, &shared) {
                if !taken.contains(&server.name) && !offer.entries.contains_key(&server.name) {
                    let refused = json!({
                        "type": "stdio",
                        "command": MCP_BRIDGE,
                        "args": ["connect", server.id],
                    });
                    offer.entries.insert(server.name.clone(), refused);
                    hidden += 1;
                }
            }
            tracing::warn!(%instance, name, hidden, "Linux still holds an older MCP registration: a session may reach a server that was removed since");
        }
        let Some(text) = config::render_entries(offer.entries) else {
            return Ok(None);
        };
        steps.next("file");
        let path = write_config(launcher, name, &text).await?;
        Ok(Some(SessionMcp {
            path,
            allowed: offer.allowed,
            servers: offer.servers,
        }))
    }

    /// One try, for tests of what it writes.
    #[cfg(test)]
    pub(crate) async fn session_config(
        &self,
        bridge: &AccountBridge,
        launcher: &dyn Launcher,
        cwd: &Path,
        name: &str,
        tools: SessionTools<'_>,
    ) -> Option<SessionMcp> {
        // As when its hub has registered everything.
        bridge.set_registered(Some(u64::MAX));
        self.write_session(bridge, launcher, cwd, name, tools, &mut Steps::default())
            .await
            .unwrap()
    }
}

/// Stores `text` in Linux with `cm-mcp write-config` and returns the file's path there.
async fn write_config(launcher: &dyn Launcher, name: &str, text: &str) -> Result<String, String> {
    let argv = vec![
        MCP_BRIDGE.to_owned(),
        "write-config".to_owned(),
        name.to_owned(),
    ];
    let GuestPipe { input, mut output } = launcher.launch(argv).await?;
    for message in [
        ToGuest::Data(Bytes::copy_from_slice(text.as_bytes())),
        ToGuest::Eof,
    ] {
        input
            .send(message)
            .await
            .map_err(|_| "the program ended early".to_owned())?;
    }
    let mut said = Vec::new();
    while let Some(chunk) = output.recv().await {
        if said.len() + chunk.len() > MAX_CONFIG_PATH {
            return Err("the program said too much".to_owned());
        }
        said.extend_from_slice(&chunk);
    }
    let path = String::from_utf8(said).map_err(|_| "the path is not text".to_owned())?;
    let path = path.trim_end_matches('\n');
    let is_valid = path.starts_with('/') && !path.chars().any(char::is_control);
    if is_valid {
        Ok(path.to_owned())
    } else {
        Err("the program did not say where it wrote the file".into())
    }
}
