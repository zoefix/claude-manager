//! Push notifications cannot wait for a handshake: the phone may be asleep when the computer has
//! something to say. So the computer hands each phone a key when they pair and seals every
//! notification with it; the push services and the relay carry bytes they cannot read.
//!
//! What a notification says is a [`PushMessage`], which [`PushMessage::build`] makes from a card
//! or a turn's end and the phone's preferences. [`PushNotification`] is its first, smaller
//! reading, kept for code built on it. See `docs/daemon-chat/push-format.md`.

mod build;
mod crew;
mod envelope;
mod fields;
mod frame;
pub mod limits;
mod message;
mod message_codec;
mod notification;
mod rotation;
mod words;

use std::fmt;

use chacha20poly1305::aead::{Aead, Payload};
use chacha20poly1305::{KeyInit, XChaCha20Poly1305, XNonce};
use zeroize::Zeroizing;

use crate::codec::Field;
use crate::error::{Error, FormatError};
use crate::keys::KEY_LEN;
use crate::random;

pub use build::{PushTarget, PushTrigger};
pub use crew::{PushCrew, PushCrewNeed};
pub use envelope::{computer_of_collapse_id, push_collapse_id};
pub use message::{
    PushActions, PushMessage, PushMessageDetail, PushMessageKind, PushQuota, PushText,
};
pub use notification::{
    MAX_BODY_LEN, MAX_COLLAPSE_ID_LEN, MAX_PUSH_TEXT_LEN, MAX_TITLE_LEN, PUSH_SERVICE_LIMIT,
    PushKind, PushNotification,
};
pub use rotation::{PushKeyOffer, PushKeyRing, PushKeys, RotationId};

const CONTEXT: &[u8] = b"cm-remote push v1";
// Long enough to pick at random for every payload without counting them.
const NONCE_LEN: usize = 24;
const TAG_LEN: usize = 16;

#[derive(Clone)]
pub struct PushKey(Zeroizing<[u8; KEY_LEN]>);

impl fmt::Debug for PushKey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("PushKey(..)")
    }
}

impl PushKey {
    pub fn generate() -> Result<Self, Error> {
        random::secret_bytes().map(Self)
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self, Error> {
        random::exact_secret(bytes).map(Self)
    }

    /// Copies the key straight into wiped memory, leaving no copy on the stack.
    pub(crate) fn from_field(field: Field<'_>) -> Result<Self, FormatError> {
        let mut key = Zeroizing::new([0u8; KEY_LEN]);
        key.copy_from_slice(field.exact(KEY_LEN)?);
        Ok(Self(key))
    }

    /// For the platform's secure storage, and for the grant a newly paired phone receives.
    pub fn as_bytes(&self) -> &[u8; KEY_LEN] {
        &self.0
    }

    pub fn seal(&self, plaintext: &[u8]) -> Result<Vec<u8>, Error> {
        // Sent in the clear ahead of the ciphertext.
        let nonce = random::public_bytes::<NONCE_LEN>()?;
        let ciphertext = self
            .cipher()
            .encrypt(XNonce::from_slice(&nonce), payload(plaintext))
            // The cipher reports no cause; it only fails when the input is absurdly long.
            .map_err(|_: chacha20poly1305::aead::Error| Error::PushRejected)?;
        let mut sealed = Vec::with_capacity(NONCE_LEN + ciphertext.len());
        sealed.extend_from_slice(&nonce);
        sealed.extend_from_slice(&ciphertext);
        Ok(sealed)
    }

    pub fn open(&self, sealed: &[u8]) -> Result<Zeroizing<Vec<u8>>, Error> {
        if sealed.len() < NONCE_LEN + TAG_LEN {
            return Err(Error::PushRejected);
        }
        let (nonce, ciphertext) = sealed.split_at(NONCE_LEN);
        self.cipher()
            .decrypt(XNonce::from_slice(nonce), payload(ciphertext))
            .map(Zeroizing::new)
            // The cipher deliberately does not say why a payload failed.
            .map_err(|_: chacha20poly1305::aead::Error| Error::PushRejected)
    }

    fn cipher(&self) -> XChaCha20Poly1305 {
        XChaCha20Poly1305::new(self.0.as_slice().into())
    }
}

fn payload(message: &[u8]) -> Payload<'_, '_> {
    Payload {
        msg: message,
        aad: CONTEXT,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_phone_reads_what_the_computer_sealed() {
        let key = PushKey::generate().unwrap();
        let on_phone = PushKey::from_bytes(key.as_bytes()).unwrap();
        let sealed = key.seal("Claude 在等你核准".as_bytes()).unwrap();
        assert_eq!(
            on_phone.open(&sealed).unwrap().as_slice(),
            "Claude 在等你核准".as_bytes()
        );
    }

    #[test]
    fn the_same_text_never_seals_to_the_same_bytes() {
        let key = PushKey::generate().unwrap();
        assert_ne!(key.seal(b"done").unwrap(), key.seal(b"done").unwrap());
    }

    #[test]
    fn another_phone_cannot_read_it() {
        let sealed = PushKey::generate().unwrap().seal(b"done").unwrap();
        assert!(matches!(
            PushKey::generate().unwrap().open(&sealed),
            Err(Error::PushRejected)
        ));
    }

    #[test]
    fn debug_output_leaves_the_key_out() {
        let key = PushKey::from_bytes(&[42u8; KEY_LEN]).unwrap();
        assert_eq!(format!("{key:?}"), "PushKey(..)");
    }

    #[test]
    fn altered_or_cut_payloads_are_refused() {
        let key = PushKey::generate().unwrap();
        let mut sealed = key.seal(b"done").unwrap();
        assert!(key.open(&sealed[..NONCE_LEN + TAG_LEN - 1]).is_err());
        sealed[NONCE_LEN] ^= 1;
        assert!(key.open(&sealed).is_err());
    }
}
