use std::str::Utf8Error;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("a key must be {expected} bytes long, not {actual}")]
    KeyLength { expected: usize, actual: usize },
    #[error("the phone is not paired with this computer")]
    UnknownPhone,
    #[error("the handshake or an encrypted message was rejected")]
    Noise(#[source] snow::Error),
    #[error("the push payload was rejected")]
    PushRejected,
    #[error("the push payload is not valid base64")]
    PushEncoding(#[source] base64::DecodeError),
    #[error("the Live Activity state was sealed under another key")]
    LiveKeyMismatch,
    #[error("the Live Activity summary could not be written or read")]
    LiveSummary(#[source] serde_json::Error),
    #[error("{actual} bytes do not fit in one encrypted frame of at most {limit}")]
    TooLong { limit: usize, actual: usize },
    #[error("the system could not supply random bytes")]
    Random(#[source] getrandom::Error),
    #[error("a payload is malformed")]
    Format(#[from] FormatError),
    #[error("the computer chose protocol version {0}, which the phone did not offer")]
    UnofferedVersion(u16),
    #[error(
        "a relay that takes {actual} bytes per payload is too small; at least {minimum} are needed"
    )]
    PayloadLimit { minimum: usize, actual: usize },
}

impl From<snow::Error> for Error {
    fn from(error: snow::Error) -> Self {
        Self::Noise(error)
    }
}

/// Bytes that do not follow one of this crate's formats, or a value it cannot carry. It names
/// the part at fault but never repeats what that part held.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum FormatError {
    #[error("the data ends {missing} bytes early")]
    Truncated { missing: usize },
    #[error("{count} unexpected bytes follow the data")]
    TrailingBytes { count: usize },
    #[error("{what} is {actual} bytes long; the limit is {limit}")]
    TooLong {
        what: &'static str,
        limit: usize,
        actual: usize,
    },
    #[error("{what} cannot be {actual} bytes long")]
    Length { what: &'static str, actual: usize },
    #[error("format version {0} is not supported")]
    UnsupportedVersion(u8),
    #[error("unknown message tag {0:#04x}")]
    UnknownTag(u8),
    #[error("unknown field {0:#04x}, which may not be ignored")]
    UnknownField(u8),
    #[error("field {0:#04x} is repeated or out of order")]
    FieldOrder(u8),
    #[error("{0} is missing")]
    Missing(&'static str),
    #[error("{what} is not UTF-8")]
    Utf8 {
        what: &'static str,
        #[source]
        source: Utf8Error,
    },
    #[error("{0} contains characters that are not allowed")]
    Text(&'static str),
    #[error("{0} has a value that is not allowed")]
    Value(&'static str),
}

/// Why scanned text is not a pairing invite this phone may use. Like [`FormatError`], it names
/// the part at fault but never repeats what it held, so it can be shown and logged.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum InviteError {
    #[error("this is not a pairing invite")]
    NotAnInvite,
    #[error("this pairing invite has format {0}, which this version does not read")]
    UnsupportedVersion(u8),
    #[error("the pairing invite is {actual} characters long; the limit is {limit}")]
    TooLong { limit: usize, actual: usize },
    #[error("the pairing invite is damaged")]
    Damaged,
    #[error("{0} in the pairing invite is malformed")]
    Field(&'static str),
    #[error("the pairing invite names a server this app does not use")]
    ServerNotAllowed,
}
