use std::io;
use std::path::PathBuf;
use std::time::Duration;

use cm_guest::GuestError;
use cm_netstack::AttachError;
use cm_vm::VmError;
use cm_vm::disk::DiskError;
use cm_vm::image::ImageError;
use cm_vm::seed::SeedError;

use crate::exit_ip::ExitIpError;
use crate::project_path::Rejection;
use crate::state::Failure;

#[derive(Debug, thiserror::Error)]
pub enum InstanceError {
    #[error("the account's Linux has not been created")]
    NotCreated,

    #[error("the account's Linux already exists")]
    AlreadyCreated,

    #[error("{0} exists but is not a complete account; it is left untouched")]
    UnknownFiles(PathBuf),

    /// The folder on another disk that holds the account's Linux disk is away, refused by the
    /// system or another one, or the disk is not in it. Nothing was made in its place.
    #[error("the folder with the account's Linux disk is not available: {root}")]
    DiskLocationMissing {
        root: PathBuf,
        #[source]
        source: io::Error,
    },

    #[error("no Linux base image is installed")]
    NoBaseImage,

    #[error("the Mac account has no passwd entry")]
    UnknownHostAccount,

    #[error("the account is busy: {0}")]
    Busy(&'static str),

    /// The export's gate refused the Claude sign-in the stopped Linux holds.
    #[error("this account's Claude sign-in may not be copied")]
    CopyRestricted,

    /// The export's gate was not content to leave behind this many folders of `codex --worktree`.
    #[error("a copy leaves {0} of Codex's worktrees behind")]
    CodexWorktreesLeftOut(u32),

    /// A copy cannot leave out what is in a keyring, and Codex's sign-in is for one computer.
    #[error("Codex keeps its sign-in in the account's keyring")]
    CodexSignInInKeyring,

    #[error("this terminal has reached its image limit; open a new tab to continue")]
    ImagePasteLimit,

    #[error("this terminal ended before the image could be pasted")]
    ImagePasteEnded,

    #[error("the account has no proxy")]
    NoProxy,

    #[error("Linux is not running")]
    NotRunning,

    #[error("Linux did not start ({0})")]
    StartFailed(Failure),

    #[error("Linux was stopped before it became ready")]
    StoppedWhileStarting,

    /// Asked for something of Claude's; nothing of it was read, written or started.
    #[error("the account has no Claude")]
    NoClaude,

    #[error("Claude Code is not installed yet: {0}")]
    ProvisioningFailed(String),

    #[error("Claude Code {0} has not been released")]
    ClaudeVersionUnreleased(cm_model::ClaudeVersion),

    #[error("cannot switch Claude Code to {version}: {message}")]
    ClaudeVersionSwitchFailed {
        version: cm_model::ClaudeVersion,
        message: String,
    },

    #[error("cannot share {path}")]
    InvalidProject {
        path: PathBuf,
        #[source]
        reason: Rejection,
    },

    #[error("unknown time zone {0:?}")]
    InvalidTimezone(String),

    #[error("unsupported locale {0:?}")]
    InvalidLocale(String),

    #[error("{operation} did not finish within {timeout:?}")]
    Timeout {
        operation: &'static str,
        timeout: Duration,
    },

    #[error("cannot determine the exit IP")]
    ExitIp(#[from] ExitIpError),

    #[error("base image problem")]
    Image(#[from] ImageError),

    #[error("disk problem")]
    Disk(#[from] DiskError),

    #[error("cannot write the first-boot configuration")]
    Seed(#[from] SeedError),

    #[error("the packages that ship with the app cannot be used")]
    Packages(#[from] crate::packages::PackagesError),

    #[error("VM problem")]
    Vm(#[from] VmError),

    #[error("cannot talk to Linux")]
    Guest(#[from] GuestError),

    #[error("{action} failed inside Linux: {detail}")]
    GuestCommand {
        action: &'static str,
        detail: String,
    },

    /// Bytes free on Linux's disk, and those an attached file needs there.
    #[error("Linux has {available} bytes free and needs {needed}")]
    NotEnoughLinuxDisk { available: u64, needed: u64 },

    /// Too little room on the computer's own disk for an export: the drive's letter on Windows,
    /// and the bytes the export needs there and those free before it began, when known.
    #[error("the computer's disk has too little free space for the export")]
    NotEnoughHostDisk {
        drive: Option<char>,
        needed: Option<u64>,
        available: Option<u64>,
    },

    #[error("cannot attach the network gateway")]
    Network(#[from] AttachError),

    #[error("invalid account record: {0}")]
    Record(String),

    #[error("the account record is not valid JSON")]
    RecordFormat(#[source] serde_json::Error),

    #[error("I/O error while {context}")]
    Io {
        context: &'static str,
        #[source]
        source: io::Error,
    },

    #[error("the account runtime has shut down")]
    ShutDown,

    #[error("{path} changed after it was read")]
    InstructionsChanged { path: String },

    #[error("{path} cannot be edited here ({reason})")]
    InstructionsUnsupported { path: String, reason: &'static str },

    #[error("{path} is larger than {limit} bytes")]
    InstructionsTooLarge { path: String, limit: usize },

    #[error("invalid change to the instructions: {0}")]
    InvalidInstructions(&'static str),

    /// Refused on this computer, before Linux hears of it.
    #[error("invalid receiver plugin: {0}")]
    InvalidPlugin(&'static str),

    #[error("cannot set up SSH access from this computer")]
    LocalSshKeys(#[from] crate::local_ssh_keys::LocalSshKeysError),

    #[error("Claude Desktop cannot be used")]
    Desktop(#[from] crate::desktop::DesktopError),

    #[error("Google Chrome cannot be used")]
    Chrome(#[from] crate::desktop::ChromeError),

    #[error("Codex cannot be used")]
    Codex(#[from] crate::codex::CodexError),

    /// It is in Linux still, in part at least; removing it again goes on from there. `is_linked`:
    /// the person's `~/.codex` was to go too, but leads to another folder, so nothing was touched.
    #[error("Codex was not removed: {reason}")]
    CodexNotRemoved { is_linked: bool, reason: String },

    /// The same for Claude, whose conversations and sign-ins are in `~/.claude` and beside it.
    #[error("Claude was not removed: {reason}")]
    ClaudeNotRemoved { is_linked: bool, reason: String },
}

impl InstanceError {
    pub(crate) fn io(context: &'static str) -> impl FnOnce(io::Error) -> Self {
        move |source| Self::Io { context, source }
    }

    /// A background task died; the only way is a panic, which is a bug.
    pub(crate) fn join(context: &'static str) -> impl FnOnce(tokio::task::JoinError) -> Self {
        move |error| Self::Io {
            context,
            source: io::Error::other(error),
        }
    }
}

pub(crate) type Result<T, E = InstanceError> = std::result::Result<T, E>;

/// The end of some guest output, fit for a one-line message (see `cm_guest::excerpt`).
pub(crate) fn excerpt(text: &str) -> String {
    cm_guest::excerpt(text)
}

/// An error and its causes on one line, for state messages and logs.
pub(crate) fn chain(error: &(dyn std::error::Error + 'static)) -> String {
    let mut text = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        text.push_str(": ");
        text.push_str(&cause.to_string());
        source = cause.source();
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn excerpts_keep_the_end_on_one_clean_line() {
        assert_eq!(excerpt("E: one\n\x1b[31mE: two\r\n"), "E: one [31mE: two");
        let long = "x".repeat(1000);
        let cut = excerpt(&long);
        assert_eq!(cut.chars().count(), 601);
        assert!(cut.starts_with('…'));
    }

    #[test]
    fn chain_lists_every_cause() {
        let error = InstanceError::io("reading x")(io::Error::other("disk on fire"));
        assert_eq!(chain(&error), "I/O error while reading x: disk on fire");
    }
}
