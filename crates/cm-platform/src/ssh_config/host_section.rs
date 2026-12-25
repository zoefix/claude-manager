//! What the managed folder's `config` and `known_hosts` say about each account, and the
//! checks that keep anything else out of them.

use std::fmt::Write as _;
use std::path::Path;

use super::{SshConfigError, SshHost};

const MAX_ALIAS_LEN: usize = 64;
/// The longest name `cm_vm::seed` gives a Linux user.
const MAX_USER_LEN: usize = 32;
const MAX_PROGRAM_LEN: usize = 4096;
const MAX_KEY_LINE_LEN: usize = 8 * 1024;
pub(super) const MAX_PRIVATE_KEY_LEN: usize = 16 * 1024;
const KEY_TYPE: &str = "ssh-ed25519";
/// Base64 of the key type and the length of the 32-byte key that follows.
const KEY_DATA_START: &str = "AAAAC3NzaC1lZDI1NTE5AAAAI";
const KEY_DATA_LEN: usize = 68;

const HEADER: &str = "\
# Claude Manager writes this file and replaces it whenever it starts; changes are lost.
# Turn SSH access on or off for an account in the app.
";

/// Whose `ssh` reads the files, and whose shell runs the `ProxyCommand`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Platform {
    Unix,
    Windows,
}

impl Platform {
    pub(super) const HOST: Self = if cfg!(windows) {
        Self::Windows
    } else {
        Self::Unix
    };
}

/// An account whose every field is safe to write into SSH's files.
pub(super) struct Entry<'a> {
    pub alias: &'a str,
    names: &'a [String],
    user: &'a str,
    instance: String,
    /// The `cm` program as the `ProxyCommand` line spells it, quotes included.
    program: String,
    /// `<type> <base64>`, without a comment.
    host_key: String,
    /// One line, without a line break.
    pub public_key: &'a str,
    pub private_key: &'a str,
}

/// Checks every host; nothing is written unless all of them pass.
pub(super) fn check(
    hosts: &[SshHost],
    platform: Platform,
) -> Result<Vec<Entry<'_>>, SshConfigError> {
    let mut entries: Vec<Entry<'_>> = Vec::with_capacity(hosts.len());
    for host in hosts {
        let invalid = |what| SshConfigError::InvalidHost {
            alias: host.alias.clone(),
            what,
        };
        if !is_alias(&host.alias) {
            return Err(invalid("alias"));
        }
        if entries.iter().any(|entry| entry.alias == host.alias) {
            return Err(invalid("alias (used twice)"));
        }
        if host.names.is_empty() || !host.names.iter().all(|name| is_alias(name)) {
            return Err(invalid("name"));
        }
        let mut taken = entries.iter().flat_map(|entry| entry.names);
        if taken.any(|name| host.names.contains(name)) {
            return Err(invalid("name (used twice)"));
        }
        if !is_user_name(&host.user) {
            return Err(invalid("user name"));
        }
        let program =
            quoted_program(&host.program, platform).ok_or_else(|| invalid("program path"))?;
        let (kind, data) = key_fields(&host.host_key).ok_or_else(|| invalid("host key"))?;
        let public_key = host.public_key.trim_end_matches(['\r', '\n']);
        key_fields(public_key).ok_or_else(|| invalid("public key"))?;
        let private_key = host.private_key.as_str();
        if private_key.is_empty()
            || private_key.len() > MAX_PRIVATE_KEY_LEN
            || private_key.contains('\0')
        {
            return Err(invalid("private key"));
        }
        entries.push(Entry {
            alias: &host.alias,
            names: &host.names,
            user: &host.user,
            instance: host.instance.to_string(),
            program,
            host_key: format!("{kind} {data}"),
            public_key,
            private_key,
        });
    }
    Ok(entries)
}

/// The managed `config`: one section for each name of an account, for the folder named `folder`
/// in `~/.ssh`.
pub(super) fn config(entries: &[Entry<'_>], folder: &str) -> String {
    let mut text = HEADER.to_owned();
    for entry in entries {
        let Entry {
            alias,
            names,
            user,
            instance,
            program,
            ..
        } = entry;
        for name in *names {
            // Writing to a String cannot fail.
            let _ = write!(
                text,
                "
Host {name}
  IgnoreUnknown IdentityAgent,UpdateHostKeys,AddKeysToAgent
  HostName {alias}.claude-manager.invalid
  User {user}
  ProxyCommand {program} ssh-proxy {instance}
  ProxyJump none
  IdentityFile \"~/.ssh/{folder}/keys/{alias}\"
  IdentitiesOnly yes
  IdentityAgent none
  AddKeysToAgent no
  UserKnownHostsFile \"~/.ssh/{folder}/known_hosts\"
  GlobalKnownHostsFile /dev/null
  HostKeyAlias {alias}
  StrictHostKeyChecking yes
  UpdateHostKeys no
  ForwardAgent no
  ForwardX11 no
  ClearAllForwardings yes
"
            );
        }
    }
    text
}

/// The managed `known_hosts`: each account's host key under its alias.
pub(super) fn known_hosts(entries: &[Entry<'_>]) -> String {
    entries
        .iter()
        .map(|entry| format!("{} {}\n", entry.alias, entry.host_key))
        .collect()
}

/// A name that is a whole `Host` pattern, a file name and a `known_hosts` name at once.
pub(super) fn is_alias(alias: &str) -> bool {
    alias.len() <= MAX_ALIAS_LEN
        && alias.starts_with(|first: char| first.is_ascii_lowercase())
        && alias
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

fn is_user_name(name: &str) -> bool {
    name.len() <= MAX_USER_LEN
        && name.starts_with(|first: char| first.is_ascii_lowercase())
        && name.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'_' | b'-')
        })
}

/// The key type and data of an Ed25519 public key line, whose comment is dropped. Claude
/// Manager makes no other kind, and its data always starts and measures the same.
fn key_fields(line: &str) -> Option<(&str, &str)> {
    let line = line.trim_end_matches(['\r', '\n']);
    if line.len() > MAX_KEY_LINE_LEN || line.chars().any(char::is_control) {
        return None;
    }
    let mut fields = line.split(' ').filter(|field| !field.is_empty());
    let kind = fields.next()?;
    let data = fields.next()?;
    let is_key = kind == KEY_TYPE
        && data.len() == KEY_DATA_LEN
        && data.starts_with(KEY_DATA_START)
        && data
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'/' | b'='));
    is_key.then_some((kind, data))
}

/// `program` in double quotes for the `ProxyCommand` line. `ssh` first replaces `%` tokens
/// and then hands the line to a shell, so both get their escapes. `None` for a path that is
/// not absolute or that no quoting keeps on one line.
fn quoted_program(program: &Path, platform: Platform) -> Option<String> {
    let text = program.to_str()?;
    if text.len() > MAX_PROGRAM_LEN || text.chars().any(char::is_control) {
        return None;
    }
    let mut quoted = String::with_capacity(text.len() + 2);
    quoted.push('"');
    match platform {
        Platform::Unix => {
            if !text.starts_with('/') {
                return None;
            }
            for character in text.chars() {
                match character {
                    '"' | '\\' | '$' | '`' => quoted.extend(['\\', character]),
                    '%' => quoted.push_str("%%"),
                    _ => quoted.push(character),
                }
            }
        }
        Platform::Windows => {
            // Forward slashes survive every Windows shell; a verbatim path would not take them.
            let text = text.strip_prefix(r"\\?\").unwrap_or(text);
            let is_on_a_drive = matches!(
                text.as_bytes(),
                [drive, b':', b'\\' | b'/', _, ..] if drive.is_ascii_alphabetic()
            );
            if !is_on_a_drive || text.contains('"') {
                return None;
            }
            for character in text.chars() {
                match character {
                    '\\' => quoted.push('/'),
                    '%' => quoted.push_str("%%"),
                    _ => quoted.push(character),
                }
            }
        }
    }
    quoted.push('"');
    Some(quoted)
}

#[cfg(test)]
#[path = "host_section_tests.rs"]
mod tests;
