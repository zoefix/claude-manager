//! What a computer and a phone share to talk through the relay server without the server being
//! able to read anything: how a phone pairs with one computer, how the two then open an
//! encrypted session and talk inside it, and how the computer seals a push notification for a
//! paired phone.
//!
//! Nothing here does I/O or reads a clock. The daemon and the phone core move the bytes and pass
//! the time in; the relay only ever sees what [`WireMessage::encode`] returns.
//!
//! # Delivery
//!
//! The relay must deliver one session's frames in the order they were sent, and none may be
//! dropped. Each frame's nonce is implied by its place in the session, so a frame that goes
//! missing, comes twice or comes early makes the next one fail to open: the session ends and
//! both sides start over in a new one, which the phone opens. When the relay reports a frame it
//! did not deliver, the sender ends that session the same way. Nothing in this crate
//! retransmits; what was in flight is the caller's to give up ([`Requests::abandon_all`],
//! [`Serving::abandon_all`]) or to ask for again in the new session.
//!
//! # Push notifications
//!
//! The computer builds one [`PushMessage`] per phone with [`PushMessage::build`] (a card or a
//! turn's end, the phone's [`NotificationPrefs`](api::NotificationPrefs) and switches), seals it
//! with the phone's push key and posts the text with the collapse id from
//! [`push_collapse_id`]. The phone reads the computer from that collapse id
//! ([`computer_of_collapse_id`]) before it opens anything, then
//! [`PushKeyRing::open_message`]. A message holds only its kind, ids, the conversation's title,
//! the detail the phone asked for and a fallback line, every text cleaned and cut to
//! [`push_limits`]; sealed it always fits the push services and the relay server with room to
//! spare, and its length is padded to 256-byte blocks. Fields a newer computer adds and kinds
//! it invents read on an older phone as a plain notification. The bytes, every field and the
//! rules are in `docs/daemon-chat/push-format.md`.

pub mod api;
mod channel;
mod codec;
mod device;
mod error;
mod keys;
pub mod live;
mod pairing;
mod push;
mod random;
mod redact;
mod rpc;
mod session;
mod text;
mod version;
mod wire;

pub use channel::{
    Body, Channel, ChannelError, ErrorCode, Event, MAX_ERROR_MESSAGE_LEN, MAX_MESSAGE_LEN,
    MAX_METHOD_LEN, MAX_PHONE_MESSAGE_LEN, MAX_PING_LEN, Message, PayloadLimit, Received,
    RemoteError, Request, RequestId, Response, SubscriptionId,
};
pub use device::DeviceId;
pub use error::{Error, FormatError, InviteError};
pub use keys::{KEY_LEN, PublicKey, StaticKeypair};
pub use pairing::{
    AwaitingGrant, COMPUTER_ID_TEXT_LEN, ComputerGrant, ComputerId, ConfirmationCode,
    MAX_APP_VERSION_LEN, MAX_INVITE_LEN, MAX_NAME_LEN, MAX_PAIRING_PAYLOAD_LEN, MAX_SERVER_LEN,
    PairingInvite, PairingOffer, PairingRequest, PendingPairing, PhoneHello, Platform,
};
pub use push::limits as push_limits;
pub use push::{
    MAX_BODY_LEN, MAX_COLLAPSE_ID_LEN, MAX_PUSH_TEXT_LEN, MAX_TITLE_LEN, PUSH_SERVICE_LIMIT,
    PushActions, PushCrew, PushCrewNeed, PushKey, PushKeyOffer, PushKeyRing, PushKeys, PushKind,
    PushMessage, PushMessageDetail, PushMessageKind, PushNotification, PushQuota, PushTarget,
    PushText, PushTrigger, RotationId, computer_of_collapse_id, push_collapse_id,
};
pub use rpc::{
    Admission, EventOrder, KeepAlive, KeepAliveAction, MAX_CONCURRENT_REQUESTS, Requests, Serving,
    Subscriptions,
};
pub use session::{AcceptedSession, MAX_PLAINTEXT_LEN, Session, SessionRequest, accept_session};
pub use text::fit_text;
pub use version::ProtocolVersions;
pub use wire::{
    MAX_PAYLOAD_LEN, PairingRefusalReason, SessionId, SessionRefusalReason, VersionRange,
    WIRE_VERSION, WireMessage, refuse_unsupported,
};
