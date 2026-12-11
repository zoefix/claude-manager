//! What a computer tells a paired iPhone's Live Activity: a short summary of what works here and
//! what needs the person, sealed for that phone alone. The relay server only stores the sealed
//! text and hands it to the push service; the phone's widget opens it.
//!
//! The key comes from the phone's push key ([`LiveKey::derive`]), so nothing new is exchanged.
//! A summary ([`LiveSummary`]) is JSON with short keys, made to fit with [`LiveSummary::fit`] and
//! sealed with [`LiveKey::seal`]: ChaCha20-Poly1305 with a 12-byte nonce, the computer's id in
//! the associated data, the plaintext padded to [`LIVE_PAD`]-byte blocks. The bytes, every field
//! and a test vector are in `docs/daemon-chat/push-format.md` (即時動態).

mod fit;
mod kdf;
mod seal;
mod summary;
#[cfg(test)]
mod tests;

pub use seal::LiveKey;
pub use summary::{
    LiveAnswer, LiveItem, LiveItemKind, LiveItemState, LiveNeed, LiveNeedKind, LivePhase, LiveStep,
    LiveStepKind, LiveSummary,
};

/// The format of the summary and of the sealed state.
pub const LIVE_VERSION: u8 = 1;
/// The most bytes a summary's JSON may take, padding included.
pub const MAX_LIVE_PLAINTEXT: usize = 1024;
/// The plaintext is padded with spaces to a multiple of this.
pub const LIVE_PAD: usize = 64;
/// The longest sealed state, in base64url characters.
pub const MAX_LIVE_STATE_LEN: usize = 1411;
/// The shortest sealed state: one block of plaintext.
pub const MIN_LIVE_STATE_LEN: usize = 131;
/// Items a summary lists.
pub const MAX_LIVE_ITEMS: usize = 3;

/// The computer's name (`n`).
pub const MAX_LIVE_NAME_LEN: usize = 48;
/// A title: an item's (`h`) and the last one done (`f`).
pub const MAX_LIVE_TITLE_LEN: usize = 60;
/// A conversation's account (`w`).
pub const MAX_LIVE_ACCOUNT_LEN: usize = 24;
/// What the step is about (`x.t`): a command, a tool or a conversation's last line.
pub const MAX_LIVE_STEP_TEXT_LEN: usize = 80;
/// A member's name (`x.m`, `y.w`).
pub const MAX_LIVE_MEMBER_LEN: usize = 24;
/// The tool an approval is for (`y.tl`).
pub const MAX_LIVE_TOOL_LEN: usize = 64;
/// The command to approve or the first question (`y.q`).
pub const MAX_LIVE_QUESTION_LEN: usize = 200;
/// Where tapping an item leads (`r`).
pub const MAX_LIVE_ROUTE_LEN: usize = 80;

/// `y.act`: the person may allow.
pub const LIVE_ACT_ALLOW: u8 = 1;
/// `y.act`: the person may deny.
pub const LIVE_ACT_DENY: u8 = 2;

const _: () = assert!(MAX_LIVE_PLAINTEXT.is_multiple_of(LIVE_PAD));
