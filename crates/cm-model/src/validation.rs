use std::fmt;

use thiserror::Error;

use crate::backup::BackupPassword;

/// A value supplied by a user or client that breaks a domain rule.
#[derive(Debug, Error)]
pub enum ValidationError {
    #[error("invalid name {name:?}: {problem}")]
    Name { name: String, problem: NameProblem },
    #[error("invalid host {host:?}")]
    Host {
        host: String,
        #[source]
        problem: HostProblem,
    },
    #[error("port must be between 1 and 65535")]
    Port,
    #[error("invalid resources: {field} must be between {min} and {max}")]
    Resources {
        field: ResourceField,
        min: u32,
        max: u32,
    },
    #[error("the disk can only grow (currently {current_gib} GiB)")]
    DiskShrink { current_gib: u32 },
    #[error("unknown time zone {name:?}")]
    Timezone {
        name: String,
        #[source]
        source: Option<jiff::Error>,
    },
    #[error("invalid locale {0:?}, expected a form like en_US.UTF-8")]
    Locale(String),
    #[error("invalid proxy location correction")]
    ProxyLocation,
    #[error("invalid proxy credentials: {0}")]
    Credentials(CredentialsProblem),
    #[error("invalid value for preference {0}")]
    Preference(&'static str),
    #[error("invalid backup password: {0}")]
    BackupPassword(BackupPasswordProblem),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NameProblem {
    Empty,
    TooLong,
    ControlCharacter,
    OnlyDigits,
    LooksLikeCommand,
    LooksLikeId,
}

impl NameProblem {
    /// Stable identifier, used as an error parameter.
    pub fn code(self) -> &'static str {
        match self {
            Self::Empty => "empty",
            Self::TooLong => "too_long",
            Self::ControlCharacter => "control_character",
            Self::OnlyDigits => "only_digits",
            Self::LooksLikeCommand => "looks_like_command",
            Self::LooksLikeId => "looks_like_id",
        }
    }
}

impl fmt::Display for NameProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Empty => "must not be empty",
            Self::TooLong => "must be at most 40 characters",
            Self::ControlCharacter => "must not contain control characters",
            Self::OnlyDigits => "must not consist of digits only",
            Self::LooksLikeCommand => "must not look like a claudeN or codexN command",
            Self::LooksLikeId => "must not look like an id",
        })
    }
}

#[derive(Debug, Error)]
pub enum HostProblem {
    #[error("the host is empty")]
    Empty,
    #[error("not a valid IPv6 address")]
    Ipv6(#[source] std::net::AddrParseError),
    #[error("not a valid domain name")]
    Idna(#[source] idna::Errors),
    #[error("the domain name is too long")]
    TooLong,
    #[error("the domain name contains an invalid label")]
    Label,
    #[error("the domain name ends with a number but is not an IPv4 address")]
    NumericTopLevel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResourceField {
    Cpus,
    MemoryMib,
    DiskGib,
}

impl ResourceField {
    pub fn code(self) -> &'static str {
        match self {
            Self::Cpus => "cpus",
            Self::MemoryMib => "memoryMib",
            Self::DiskGib => "diskGib",
        }
    }
}

impl fmt::Display for ResourceField {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CredentialsProblem {
    UsernameLength,
    PasswordLength,
}

impl fmt::Display for CredentialsProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::UsernameLength => "the user name must be 1 to 255 bytes",
            Self::PasswordLength => "the password must be 1 to 255 bytes",
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackupPasswordProblem {
    TooShort,
    TooLong,
}

impl fmt::Display for BackupPasswordProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooShort => write!(
                f,
                "it must be at least {} characters",
                BackupPassword::MIN_CHARS
            ),
            Self::TooLong => write!(f, "it must be at most {} bytes", BackupPassword::MAX_BYTES),
        }
    }
}

/// A string that names none of an enum's variants.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("unknown {kind} {value:?}")]
pub struct ParseEnumError {
    pub kind: &'static str,
    pub value: String,
}
