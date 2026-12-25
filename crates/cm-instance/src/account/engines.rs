//! The account's two sign-ins of Claude Code (`docs/engines.md`): its own place (`~/.claude`),
//! and a second one, kept for the account Claude Desktop is signed in with where that is another
//! one. Only addresses and yes or no leave Linux: never a token, nor how long one is.

use std::sync::Arc;
use std::time::Duration;

use cm_guest::RunOpts;
use serde::Deserialize;

use super::email;
use super::identity::CliLogin;
use crate::error::{InstanceError, Result};
use crate::runtime::Inner;

pub(crate) const SCRIPT: &str = concat!(
    include_str!("identity.py"),
    include_str!("engines.py"),
    include_str!("engines_main.py"),
);
const TIMEOUT: Duration = Duration::from_secs(15);
const MAX_OUTPUT: usize = 4 * 1024;

/// Where Claude Code keeps a sign-in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EnginePlace {
    /// Claude Code's own.
    Own,
    /// The second one ([`SECOND_PLACE`], as `CLAUDE_CONFIG_DIR`).
    Second,
}

/// What Claude Code signs in with in one place.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PlaceSignIn {
    pub login: CliLogin,
    /// Whom it names; with [`CliLogin::None`] only a copy of Claude Desktop's.
    pub email: Option<String>,
    /// The sign-in is stored and has ended.
    pub has_ended: bool,
    /// The organization Claude Code recorded beside the address (`docs/cross-account.md`).
    pub organization: Option<SignInOrganization>,
}

/// An organization of Claude accounts, as Claude Code records the one a place is signed in to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignInOrganization {
    pub id: uuid::Uuid,
    /// Absent when Claude Code recorded none, or one too long or with control characters.
    pub name: Option<String>,
}

/// Both places and the account Claude Desktop is signed in with, as read from Linux.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SignIns {
    pub cli: PlaceSignIn,
    pub second: Option<PlaceSignIn>,
    /// The address Claude Desktop recorded, or left in Claude Code's own file.
    pub desktop: Option<String>,
    /// Without an address: its Code tab last worked with an API, not with an account.
    pub desktop_uses_api: bool,
    /// Without an address: Claude Desktop was installed in this Linux, so somebody may be signed
    /// in to it; it names nobody before its Code tab is used.
    pub has_desktop: bool,
}

/// How one engine stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EngineStanding {
    Ready {
        email: Option<String>,
    },
    Ended {
        email: Option<String>,
    },
    /// Claude Desktop is signed in as `email` and Claude Code is not; `authorized_as` is whom
    /// the second place is signed in as instead.
    NeedsAuthorization {
        email: String,
        authorized_as: Option<String>,
    },
    SignedOut,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Engines {
    pub cli: EngineStanding,
    pub desktop: EngineStanding,
    /// Where Claude Desktop's account is signed in, or would be.
    pub desktop_place: EnginePlace,
    /// Claude Code's own sign-in is Claude Desktop's account.
    pub is_one_sign_in: bool,
}

fn is_same(one: Option<&str>, other: &str) -> bool {
    one.is_some_and(|one| one.trim().to_lowercase() == other.trim().to_lowercase())
}

impl SignIns {
    /// Claude Code's own sign-in as if it was not there: it was made for Claude Desktop's account
    /// `expected`, and nobody verified yet that it is that account's.
    pub fn withhold_own(&mut self, expected: &str) {
        if self.cli.login == CliLogin::Stored {
            self.cli = PlaceSignIn::default();
        }
        if self.desktop.is_none() {
            self.desktop = Some(expected.to_owned());
        }
    }

    /// The one rule (`docs/engines.md`〈兩個引擎〉).
    pub fn engines(&self) -> Engines {
        let of_own = |place: &PlaceSignIn| match (place.login, place.has_ended) {
            (CliLogin::None, _) => EngineStanding::SignedOut,
            (CliLogin::Stored, true) => EngineStanding::Ended {
                email: place.email.clone(),
            },
            (CliLogin::Stored | CliLogin::Configured, _) => EngineStanding::Ready {
                email: place.email.clone(),
            },
        };
        let cli = of_own(&self.cli);
        let Some(desktop) = &self.desktop else {
            return Engines {
                cli,
                desktop: EngineStanding::SignedOut,
                desktop_place: EnginePlace::Second,
                is_one_sign_in: false,
            };
        };
        let is_stored = |place: &PlaceSignIn| {
            place.login == CliLogin::Stored && is_same(place.email.as_deref(), desktop)
        };
        let second = self.second.as_ref().filter(|second| is_stored(second));
        if is_stored(&self.cli)
            && !(self.cli.has_ended && second.is_some_and(|second| !second.has_ended))
        {
            return Engines {
                desktop: cli.clone(),
                cli,
                desktop_place: EnginePlace::Own,
                is_one_sign_in: true,
            };
        }
        if let Some(second) = second {
            return Engines {
                cli,
                desktop: of_own(second),
                desktop_place: EnginePlace::Second,
                is_one_sign_in: false,
            };
        }
        Engines {
            desktop: EngineStanding::NeedsAuthorization {
                email: desktop.clone(),
                authorized_as: self
                    .second
                    .as_ref()
                    .filter(|second| second.login == CliLogin::Stored)
                    .and_then(|second| second.email.clone()),
            },
            desktop_place: match self.cli.login {
                CliLogin::None => EnginePlace::Own,
                CliLogin::Configured | CliLogin::Stored => EnginePlace::Second,
            },
            cli,
            is_one_sign_in: false,
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Read {
    cli: ReadPlace,
    #[serde(default)]
    second: Option<ReadPlace>,
    #[serde(default)]
    desktop: Option<String>,
    #[serde(default)]
    desktop_uses_api: bool,
    #[serde(default)]
    has_desktop: bool,
}

#[derive(Deserialize)]
struct ReadPlace {
    login: CliLogin,
    #[serde(default)]
    email: Option<String>,
    #[serde(default)]
    ended: bool,
    #[serde(default)]
    organization: Option<ReadOrganization>,
}

#[derive(Deserialize)]
struct ReadOrganization {
    id: String,
    #[serde(default)]
    name: Option<String>,
}

/// The longest organization name taken, in characters.
const MAX_ORGANIZATION_NAME: usize = 200;

impl ReadOrganization {
    fn checked(self) -> Option<SignInOrganization> {
        let id = uuid::Uuid::parse_str(&self.id).ok()?;
        let name = self.name.map(|name| name.trim().to_owned()).filter(|name| {
            !name.is_empty()
                && name.chars().count() <= MAX_ORGANIZATION_NAME
                && !name.chars().any(char::is_control)
        });
        Some(SignInOrganization { id, name })
    }
}

impl ReadPlace {
    fn checked(self) -> PlaceSignIn {
        let email = self.email.as_deref().and_then(email);
        PlaceSignIn {
            login: self.login,
            organization: email
                .is_some()
                .then(|| self.organization.and_then(ReadOrganization::checked))
                .flatten(),
            email,
            has_ended: self.ended,
        }
    }
}

/// The script's answer; `None` for anything it does not print.
pub(crate) fn parse(output: &str) -> Option<SignIns> {
    let read: Read = serde_json::from_str(output.trim()).ok()?;
    let cli = read.cli.checked();
    let desktop = read.desktop.as_deref().and_then(email).or_else(|| {
        // Claude Code with nobody signed in copies the account Claude Desktop gave it; where an
        // organization's settings keep the hook from recording, that is the only sign.
        (cli.login == CliLogin::None)
            .then(|| cli.email.clone())
            .flatten()
    });
    Some(SignIns {
        cli,
        second: read.second.map(ReadPlace::checked),
        desktop,
        desktop_uses_api: read.desktop_uses_api,
        has_desktop: read.has_desktop,
    })
}

pub(crate) async fn read(inner: &Arc<Inner>) -> Result<SignIns> {
    let client = inner.claude_machine()?.connected_client().await?;
    let options = RunOpts {
        timeout: TIMEOUT,
        max_output: MAX_OUTPUT,
        ..RunOpts::default()
    };
    let command = format!(
        "# cm-engines: read\nexec python3 -I -c {}",
        cm_guest::quote(SCRIPT)
    );
    let output = client.run(&command, options).await?;
    let found = (output.status.is_success() && !output.truncated)
        .then(|| parse(&output.stdout_text()))
        .flatten();
    found.ok_or_else(|| InstanceError::GuestCommand {
        action: "reading the account's sign-ins",
        detail: cm_guest::excerpt(&output.stderr_text()),
    })
}

#[cfg(test)]
#[path = "engines_tests.rs"]
mod tests;
