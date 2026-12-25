//! What a granted session may not do (`docs/security.md`〈信任邊界〉): what stays with the person at
//! this computer, however much they trust who they let in. Everything else it does as the app
//! here would. Every request passes here, with its parameters, before anything carries it out.

use cm_proto::method::{InstanceMoveDisk, METHODS, Method, PrefsUpdate, STREAM_METHODS};
use cm_proto::{ApiError, DiskTarget};
use serde_json::Value;

/// Every method of these groups, but those named beside them.
const REFUSED_GROUPS: &[(&str, &[&str])] = &[
    // Who is signed in to Claude Manager here, and what is theirs at its server.
    (
        "auth.",
        &[
            "auth.status",
            "auth.signInOptions",
            "auth.passkeys",
            "auth.identities",
        ],
    ),
    ("profile.", &[]),
    ("store.", &[]),
    ("developer.", &[]),
    // The app itself and its plugins, these sessions among them.
    ("update.", &["update.status"]),
    ("plugin.", &[]),
    // Everything there is here at once, secrets included.
    ("backup.", &[]),
    ("account.archive.", &[]),
    // Who else gets in.
    ("remote.", &["remote.status", "remote.activity"]),
    // What whoever sits here is told, and whether.
    ("deskNotice.", &[]),
];

const REFUSED_METHODS: &[&str] = &[
    // The whole computer.
    "system.shutdown",
    "system.reset",
    "instance.stopAll",
    "instance.delete",
    "instance.removeProvider",
    // Paths on this computer.
    "browser.openFile",
    "folder.add",
    "crew.giveFolder",
    "diskLocation.check",
    "diskLocation.relocate",
    "diskLocation.setDefault",
    // Ways in, or traces on this computer, that outlast the session.
    "ssh.enable",
    "sshServer.installKey",
    "sshServer.scanConfig",
    "sshServer.import",
    "shortcuts.install",
    "shortcuts.uninstall",
    "port.add",
    "port.update",
    // What the person agreed to about their accounts' conversations.
    "crossAccount.setConsent",
    // Secrets kept here that could be sent to an address of the other side's choosing.
    "voice.setKey",
    "voice.models",
    "proxy.update",
    "sshServer.update",
    "sshServer.test",
];

/// A part of a method's parameters that stays with the person, when the rest of them does not.
struct Part {
    method: &'static str,
    name: &'static str,
    is_in: fn(&Value) -> bool,
}

const REFUSED_PARTS: &[Part] = &[
    // Where voice input's services are and the way to them: the keys kept here are sent there,
    // and so is whatever the person says from then on.
    Part {
        method: PrefsUpdate::NAME,
        name: "voice",
        is_in: |params| has::<PrefsUpdate>(params, |patch| patch.voice.is_some()),
    },
    // What whoever sits here is told of while someone else is let in.
    Part {
        method: PrefsUpdate::NAME,
        name: "notices",
        is_in: |params| has::<PrefsUpdate>(params, |patch| patch.notices.is_some()),
    },
    // A folder of this computer: accounts' disks go only to places the person chose before.
    Part {
        method: InstanceMoveDisk::NAME,
        name: "to",
        is_in: |params| {
            has::<InstanceMoveDisk>(params, |wanted| {
                matches!(wanted.to, DiskTarget::Folder { .. })
            })
        },
    },
];

/// Whether `params`, read as the daemon reads them for `M`, have a part. What cannot be read
/// changes nothing: the daemon says so itself.
fn has<M: Method>(params: &Value, part: impl FnOnce(&M::Params) -> bool) -> bool {
    serde_json::from_value::<M::Params>(params.clone()).is_ok_and(|params| part(&params))
}

/// The group of `method` that is refused, when it is.
fn refused_group(method: &str) -> Option<&'static str> {
    REFUSED_GROUPS
        .iter()
        .find(|(prefix, allowed)| method.starts_with(prefix) && !allowed.contains(&method))
        .map(|(prefix, _)| *prefix)
}

/// Why a granted session may not call `method` with `params`; `None` when it may, or when there
/// is no such method, which the daemon says itself.
pub(crate) fn refusal(method: &str, params: &Value) -> Option<Refusal> {
    if let Some(name) = REFUSED_METHODS.iter().find(|name| **name == method) {
        return Some(Refusal::of((*name).to_owned()));
    }
    if let Some(group) = refused_group(method) {
        let known = METHODS.iter().chain(STREAM_METHODS);
        let known = known.copied().find(|name| *name == method);
        let method = known.map_or_else(|| format!("{group}*"), str::to_owned);
        return Some(Refusal::of(method));
    }
    let mut parts = REFUSED_PARTS.iter();
    let part = parts.find(|part| part.method == method && (part.is_in)(params))?;
    Some(Refusal {
        method: part.method.to_owned(),
        part: Some(part.name),
    })
}

/// A refused method, by its name, or by its group such as `plugin.*` when there is no such
/// method: whatever else the other side wrote goes nowhere.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Refusal {
    method: String,
    /// The part of its parameters that is refused, where the rest would do.
    part: Option<&'static str>,
}

impl Refusal {
    fn of(method: String) -> Self {
        Self { method, part: None }
    }

    pub(crate) fn method(&self) -> &str {
        &self.method
    }

    /// The answer, with the reason the app gives while it shows another computer.
    pub(crate) fn error(&self) -> ApiError {
        let method = &self.method;
        let what = match self.part {
            Some(part) => format!("{part} in {method}"),
            None => method.clone(),
        };
        ApiError::invalid_request(format!("{what} is left to the person at this computer"))
            .with_param("reason", "remote_daemon")
    }
}

#[cfg(test)]
#[path = "policy_tests.rs"]
mod tests;
