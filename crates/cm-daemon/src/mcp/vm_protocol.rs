//! Bounded metadata exchange with Linux. Guest data never becomes a host execution plan.

use std::time::Duration;

use bytes::Bytes;
use cm_instance::{MCP_ACCOUNT, MCP_FILES};
use cm_proto::{McpTransport, McpVmScope};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio_util::sync::CancellationToken;
use url::Url;

use super::pipe::{GuestPipe, Launcher, ToGuest};

const MAX_BYTES: usize = 4 * 1024 * 1024;
const LIMIT: Duration = Duration::from_secs(15);
const FILES_LIMIT: Duration = Duration::from_secs(10);
/// Five lines of eight numbers each, with room to spare.
const MAX_FILES_REPLY: usize = 1024;
const FILES_LINES: usize = 5;
pub(super) const MAX_ENTRIES: usize = 4096;
const HIDDEN_ARGUMENT: &str = "<stored in VM>";
pub(super) const STALE: &str =
    "This VM MCP entry could not be refreshed; showing its last known settings.";
const UNSUPPORTED: &str = "This VM MCP configuration is unsupported or could not be read safely.";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Entry {
    pub(super) key: String,
    pub(super) name: String,
    pub(super) scope: McpVmScope,
    pub(super) path: Option<String>,
    pub(super) transport: McpTransport,
    pub(super) enabled: bool,
    pub(super) fingerprint: String,
    pub(super) problem: Option<String>,
}

impl Entry {
    pub(super) fn check(&mut self) -> Result<(), Failure> {
        if !text(&self.name, 1024)
            || self.name.chars().count() > 256
            || !hex(&self.fingerprint)
            || self.key != key(self.scope, self.path.as_deref(), &self.name)
            || match self.scope {
                McpVmScope::User => self.path.is_some(),
                _ => !self.path.as_deref().is_some_and(clean_path),
            }
        {
            return Err(Failure::Invalid);
        }
        match &mut self.transport {
            McpTransport::Stdio {
                command,
                args,
                env_names,
            } => {
                if !text(command, 65536) || args.len() > 256 || !names(env_names, 256) {
                    return Err(Failure::Invalid);
                }
                if !args.is_empty() {
                    args.clear();
                    args.push(HIDDEN_ARGUMENT.to_owned());
                }
            }
            McpTransport::Http { url, header_names } | McpTransport::Sse { url, header_names } => {
                if !text(url, 65536) || !names(header_names, 64) {
                    return Err(Failure::Invalid);
                }
                let parsed = Url::parse(url).map_err(|_| Failure::Invalid)?;
                if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() {
                    return Err(Failure::Invalid);
                }
                *url = parsed.origin().ascii_serialization();
            }
        }
        if self.problem.is_some() && !self.is_stale() {
            self.problem = Some(UNSUPPORTED.to_owned());
        }
        Ok(())
    }

    /// Kept from an earlier scan because the last one stopped before reaching it.
    pub(super) fn is_stale(&self) -> bool {
        self.problem.as_deref() == Some(STALE)
    }

    pub(super) fn target(&self) -> Target<'_> {
        Target {
            scope: self.scope,
            path: self.path.as_deref(),
            name: &self.name,
        }
    }
}

pub(super) fn key(scope: McpVmScope, path: Option<&str>, name: &str) -> String {
    let scope = match scope {
        McpVmScope::User => "user",
        McpVmScope::Local => "local",
        McpVmScope::Project => "project",
    };
    let mut hash = Sha256::new();
    for part in [scope, path.unwrap_or_default()] {
        hash.update(part.as_bytes());
        hash.update([0]);
    }
    hash.update(name.as_bytes());
    hash.finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

pub(super) fn clean_path(path: &str) -> bool {
    path.len() <= 4096
        && text(path, 4096)
        && (path == "/"
            || path.starts_with('/')
                && path[1..]
                    .split('/')
                    .all(|part| !matches!(part, "" | "." | "..")))
}

fn text(value: &str, limit: usize) -> bool {
    !value.is_empty() && value.len() <= limit && !value.chars().any(char::is_control)
}

fn names(values: &[String], count: usize) -> bool {
    values.len() <= count && values.iter().all(|name| text(name, 1024))
}

pub(super) fn hex(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

#[derive(Serialize)]
pub(super) struct Target<'a> {
    scope: McpVmScope,
    path: Option<&'a str>,
    name: &'a str,
}

#[derive(Serialize)]
pub(super) struct Request<'a> {
    pub(super) version: u8,
    pub(super) operation: &'a str,
    pub(super) projects: &'a [String],
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) target: Option<Target<'a>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) key: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) fingerprint: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) enabled: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) local: Option<&'a str>,
}

impl<'a> Request<'a> {
    pub(super) fn scan(projects: &'a [String]) -> Self {
        Self {
            version: 1,
            operation: "scan",
            projects,
            target: None,
            key: None,
            fingerprint: None,
            enabled: None,
            local: None,
        }
    }

    /// Only what a session gets that works in the first of `folders`, those above it following,
    /// and has the local scope of `local`, one of them.
    pub(super) fn session(folders: &'a [String], local: &'a str) -> Self {
        Self {
            operation: "session",
            local: Some(local),
            ..Self::scan(folders)
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WireReply {
    version: u8,
    ok: bool,
    #[serde(default)]
    servers: Vec<Entry>,
    #[serde(default)]
    complete: bool,
    #[serde(default)]
    applied: bool,
    error: Option<String>,
    #[serde(default)]
    files: Option<String>,
}

pub(super) struct Reply {
    pub(super) entries: Vec<Entry>,
    pub(super) complete: bool,
    pub(super) applied: bool,
    /// How the registration's files were when Linux answered (`cm-mcp-sync`'s token).
    pub(super) files: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Failure {
    Unavailable,
    Invalid,
    Changed,
    NotFound,
    Unsafe,
    TimedOut,
}

pub(super) async fn invoke(
    launcher: &dyn Launcher,
    cancel: &CancellationToken,
    request: &Request<'_>,
) -> Result<Reply, Failure> {
    let exchange = async {
        let bytes = serde_json::to_vec(request).map_err(|_| Failure::Invalid)?;
        if bytes.len() > MAX_BYTES {
            return Err(Failure::Invalid);
        }
        let GuestPipe { input, mut output } = launcher
            .launch(vec![MCP_ACCOUNT.to_owned()])
            .await
            .map_err(|_| Failure::Unavailable)?;
        input
            .send(ToGuest::Data(Bytes::from(bytes)))
            .await
            .map_err(|_| Failure::Unavailable)?;
        input
            .send(ToGuest::Eof)
            .await
            .map_err(|_| Failure::Unavailable)?;
        drop(input);
        let mut bytes = Vec::new();
        while let Some(chunk) = output.recv().await {
            if bytes.len() + chunk.len() > MAX_BYTES {
                return Err(Failure::Invalid);
            }
            bytes.extend_from_slice(&chunk);
        }
        let wire: WireReply = serde_json::from_slice(&bytes).map_err(|_| Failure::Invalid)?;
        if wire.version != 1 {
            return Err(Failure::Invalid);
        }
        if !wire.ok {
            return Err(match wire.error.as_deref() {
                Some("changed") => Failure::Changed,
                Some("notFound") => Failure::NotFound,
                Some("unsafe") => Failure::Unsafe,
                _ => Failure::Invalid,
            });
        }
        let mut entries = wire.servers;
        if entries.len() > MAX_ENTRIES {
            return Err(Failure::Invalid);
        }
        let mut seen = std::collections::HashSet::new();
        for entry in &mut entries {
            entry.check()?;
            // Only the daemon marks entries stale; Linux reports what it read just now.
            if entry.is_stale() {
                entry.problem = Some(UNSUPPORTED.to_owned());
            }
            if !seen.insert(entry.key.clone()) {
                return Err(Failure::Invalid);
            }
        }
        Ok(Reply {
            entries,
            complete: wire.complete,
            applied: wire.applied,
            files: wire.files.filter(|files| hex(files)),
        })
    };
    tokio::select! {
        biased;
        () = cancel.cancelled() => Err(Failure::Unavailable),
        result = tokio::time::timeout(LIMIT, exchange) => result.map_err(|_| Failure::TimedOut)?,
    }
}

/// How the registration's files in Linux are now: `cm-mcp-files` prints one line a file and the
/// token is their SHA-256, as the registration and the scan compute it for `files`. Hashing here
/// spares Linux loading a hash library on every pass. `None` when Linux could not say.
pub(super) async fn files(launcher: &dyn Launcher, cancel: &CancellationToken) -> Option<String> {
    let asking = async {
        let GuestPipe { input, mut output } =
            launcher.launch(vec![MCP_FILES.to_owned()]).await.ok()?;
        input.send(ToGuest::Eof).await.ok()?;
        drop(input);
        let mut bytes = Vec::new();
        while let Some(chunk) = output.recv().await {
            if bytes.len() + chunk.len() > MAX_FILES_REPLY {
                return None;
            }
            bytes.extend_from_slice(&chunk);
        }
        files_token(std::str::from_utf8(&bytes).ok()?)
    };
    tokio::select! {
        biased;
        () = cancel.cancelled() => None,
        files = tokio::time::timeout(FILES_LIMIT, asking) => files.ok().flatten(),
    }
}

/// The token of what `cm-mcp-files` printed: each line `-` (no such file) or eight numbers.
fn files_token(printed: &str) -> Option<String> {
    let lines = printed.strip_suffix('\n')?;
    let is_identity = |line: &str| {
        line == "-"
            || (line.split(' ').count() == 8
                && line.split(' ').all(|number| {
                    !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit())
                }))
    };
    (lines.split('\n').count() == FILES_LINES && lines.split('\n').all(is_identity)).then(|| {
        Sha256::digest(lines.as_bytes())
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    })
}

#[cfg(test)]
mod files_tests {
    use super::files_token;

    #[test]
    fn a_files_check_is_hashed_as_the_registration_hashes_it() {
        let printed = "1 2 3 4 5 6 7 8\n-\n-\n9 10 11 12 13 14 15 16\n-\n";
        // hashlib.sha256("1 2 3 4 5 6 7 8\n-\n-\n9 10 11 12 13 14 15 16\n-".encode())
        assert_eq!(
            files_token(printed).as_deref(),
            Some("c97e11d1285a2442013ed0103b24f7f1480cf3729b01b67535d509c9e3d713ca")
        );
    }

    #[test]
    fn anything_else_linux_prints_is_no_token() {
        for printed in [
            "",
            "-\n-\n-\n-\n",
            "-\n-\n-\n-\n-",
            "-\n-\n-\n-\n-\n-\n",
            "1 2 3\n-\n-\n-\n-\n",
            "1 2 3 4 5 6 7 x\n-\n-\n-\n-\n",
            "1  2 3 4 5 6 7 8\n-\n-\n-\n-\n",
            "-1 2 3 4 5 6 7 8\n-\n-\n-\n-\n",
        ] {
            assert_eq!(files_token(printed), None, "{printed:?}");
        }
    }
}
