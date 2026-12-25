//! Claude Code's second place (`~/.claude-desktop`, its public `CLAUDE_CONFIG_DIR`), made ready
//! before anything runs in it, and Claude Code's own word (`claude auth status`) on whom a place
//! is signed in as (`docs/engines.md`).

use std::sync::Arc;
use std::time::Duration;

use cm_guest::RunOpts;
use serde::{Deserialize, Serialize};

use crate::account::{EnginePlace, email};
use crate::error::{InstanceError, Result};
use crate::runtime::Inner;

const SCRIPT: &str = include_str!("place.py");
/// The second place's folder in the home folder, as every script names it.
#[cfg(test)]
pub(crate) const SECOND_FOLDER: &str = ".claude-desktop";
const TIMEOUT: Duration = Duration::from_secs(45);
const MAX_OUTPUT: usize = 16 * 1024;
const MAX_PATH: usize = 4096;
/// The only variables a place sets: Claude Code's own, documented ones.
const VARIABLES: [&str; 2] = ["CLAUDE_CONFIG_DIR", "CLAUDE_CODE_PLUGIN_CACHE_DIR"];

/// Why the second place cannot be made, for a person to mend.
pub const TAKEN: &str =
    "~/.claude-desktop in this Linux is something else: rename it, then try again";
pub const OWN_IS_A_LINK: &str = "~/.claude in this Linux is a link, which cannot be shared with \
                                 a second place: make it a folder, then try again";

/// A place made ready.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReadyPlace {
    /// What `claude` gets to use it; nothing for Claude Code's own.
    pub env: Vec<(String, String)>,
    /// Whom `claude auth status` says it is signed in as with a Claude account; only asked for.
    pub signed_in: Option<SignedInPlace>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SignedInPlace {
    /// With a Claude account of its own, and not with a key or a token that comes before one.
    pub is_signed_in: bool,
    pub email: Option<String>,
    /// A key or a token set for the whole Linux comes before any account there.
    pub has_key: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Request<'a> {
    action: &'static str,
    place: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    cwd: Option<&'a str>,
    check: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Answer {
    #[serde(default)]
    env: std::collections::BTreeMap<String, String>,
    #[serde(default)]
    status: Option<Status>,
    #[serde(default)]
    refused: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Status {
    is_signed_in: bool,
    email: Option<String>,
    #[serde(default)]
    has_key: bool,
}

impl Status {
    fn checked(self) -> SignedInPlace {
        SignedInPlace {
            is_signed_in: self.is_signed_in,
            email: self.email.as_deref().and_then(email),
            has_key: self.has_key && !self.is_signed_in,
        }
    }
}

fn place_word(place: EnginePlace) -> &'static str {
    match place {
        EnginePlace::Own => "own",
        EnginePlace::Second => "second",
    }
}

/// Makes `place` ready for a session in `cwd` (a path inside Linux), and asks Claude Code whom
/// it is signed in as there when `check`.
pub(crate) async fn prepare(
    inner: &Arc<Inner>,
    place: EnginePlace,
    cwd: Option<&str>,
    check: bool,
) -> Result<ReadyPlace> {
    inner.require_claude()?;
    if place == EnginePlace::Own && !check {
        return Ok(ReadyPlace::default());
    }
    run(
        inner,
        &Request {
            action: "prepare",
            place: place_word(place),
            cwd,
            check,
        },
    )
    .await
}

/// Signs Claude Code out in `place` (`claude auth logout`): whom it is still signed in as.
pub(crate) async fn sign_out(inner: &Arc<Inner>, place: EnginePlace) -> Result<SignedInPlace> {
    let request = Request {
        action: "signOut",
        place: place_word(place),
        cwd: None,
        check: true,
    };
    Ok(run(inner, &request).await?.signed_in.unwrap_or_default())
}

async fn run(inner: &Arc<Inner>, request: &Request<'_>) -> Result<ReadyPlace> {
    let client = inner.claude_machine()?.connected_client().await?;
    let request = serde_json::to_string(request).expect("a place request always serializes");
    let options = RunOpts {
        timeout: TIMEOUT,
        max_output: MAX_OUTPUT,
        ..RunOpts::default()
    };
    let command = format!(
        "# cm-engines: place\nexec python3 -I -c {} {}",
        cm_guest::quote(SCRIPT),
        cm_guest::quote(&request)
    );
    let output = client.run(&command, options).await?;
    let failed = |detail: String| InstanceError::GuestCommand {
        action: "preparing Claude Code's place",
        detail,
    };
    if !output.status.is_success() || output.truncated {
        return Err(failed(cm_guest::excerpt(&output.stderr_text())));
    }
    parse(&output.stdout_text()).map_err(failed)
}

fn parse(output: &str) -> std::result::Result<ReadyPlace, String> {
    let answer: Answer = serde_json::from_str(output.trim()).map_err(|error| error.to_string())?;
    if let Some(refused) = answer.refused {
        return Err(match refused.as_str() {
            "taken" => TAKEN.to_owned(),
            "own_link" => OWN_IS_A_LINK.to_owned(),
            "folder" | "config" | "claude" => format!("refused: {refused}"),
            _ => "refused".to_owned(),
        });
    }
    let env: Vec<(String, String)> = answer.env.into_iter().collect();
    let is_fine = env.iter().all(|(name, value)| {
        VARIABLES.contains(&name.as_str())
            && value.starts_with('/')
            && value.len() <= MAX_PATH
            && !value.chars().any(char::is_control)
    });
    if !is_fine {
        return Err("an unexpected answer".to_owned());
    }
    Ok(ReadyPlace {
        env,
        signed_in: answer.status.map(Status::checked),
    })
}

#[cfg(test)]
mod tests;
