//! Sealing a summary for one phone and opening it again:
//!
//! ```text
//! state  = base64url without padding( header[6] ‖ nonce[12] ‖ ciphertext ‖ tag[16] )
//! header = version 1 ‖ kind 1 (a computer's summary) ‖ key id[4]
//! AAD    = "cm-remote live v1" ‖ 0x00 ‖ header ‖ the computer id's 16 bytes
//! ```

use std::fmt;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use chacha20poly1305::aead::{Aead, Payload};
use chacha20poly1305::{ChaCha20Poly1305, KeyInit, Nonce};
use zeroize::Zeroizing;

use super::kdf::hkdf_sha256;
use super::summary::LiveSummary;
use super::{LIVE_PAD, LIVE_VERSION, MAX_LIVE_PLAINTEXT, MAX_LIVE_STATE_LEN, MIN_LIVE_STATE_LEN};
use crate::error::{Error, FormatError};
use crate::keys::KEY_LEN;
use crate::pairing::ComputerId;
use crate::push::PushKey;
use crate::random;

const KEY_INFO: &[u8] = b"cm-remote live key v1";
const KEY_ID_INFO: &[u8] = b"cm-remote live key id v1";
const CONTEXT: &[u8] = b"cm-remote live v1";
/// A summary of one computer, as opposed to kinds a later version may add.
const KIND_COMPUTER: u8 = 1;
pub(super) const KEY_ID_LEN: usize = 4;
const HEADER_LEN: usize = 2 + KEY_ID_LEN;
const NONCE_LEN: usize = 12;
const TAG_LEN: usize = 16;
const OVERHEAD: usize = HEADER_LEN + NONCE_LEN + TAG_LEN;
const PAD: u8 = b' ';

/// The key a computer seals its summaries for one phone with, derived from that phone's push
/// key; the phone derives the same from its current or previous push key and picks by the id.
#[derive(Clone)]
pub struct LiveKey {
    key: Zeroizing<[u8; KEY_LEN]>,
    id: [u8; KEY_ID_LEN],
}

impl fmt::Debug for LiveKey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("LiveKey(..)")
    }
}

impl LiveKey {
    pub fn derive(push: &PushKey) -> Self {
        let mut key = Zeroizing::new([0u8; KEY_LEN]);
        hkdf_sha256(push.as_bytes(), &[], KEY_INFO, key.as_mut_slice());
        let mut id = [0u8; KEY_ID_LEN];
        hkdf_sha256(push.as_bytes(), &[], KEY_ID_INFO, &mut id);
        Self { key, id }
    }

    /// Names the key in the clear, so that a phone holding two push keys knows which to use.
    pub fn id(&self) -> [u8; KEY_ID_LEN] {
        self.id
    }

    /// `summary` sealed for the phone, as the relay server takes it. It must fit
    /// ([`LiveSummary::fit`]); one that does not is refused, not cut.
    pub fn seal(&self, computer: ComputerId, summary: &LiveSummary) -> Result<String, Error> {
        // Sent in the clear; a random 96-bit nonce per state is far from repeating.
        let nonce = random::public_bytes::<NONCE_LEN>()?;
        self.seal_with_nonce(computer, summary, nonce)
    }

    /// [`seal`](Self::seal) with a nonce of the caller's: for test vectors only.
    #[doc(hidden)]
    pub fn seal_with_nonce(
        &self,
        computer: ComputerId,
        summary: &LiveSummary,
        nonce: [u8; NONCE_LEN],
    ) -> Result<String, Error> {
        let mut plaintext =
            Zeroizing::new(serde_json::to_vec(summary).map_err(Error::LiveSummary)?);
        if plaintext.len() > MAX_LIVE_PLAINTEXT {
            return Err(Error::TooLong {
                limit: MAX_LIVE_PLAINTEXT,
                actual: plaintext.len(),
            });
        }
        let padded = plaintext.len().next_multiple_of(LIVE_PAD);
        plaintext.resize(padded, PAD);
        let header = self.header();
        let aad = associated_data(&header, computer);
        let ciphertext = self
            .cipher()
            .encrypt(
                Nonce::from_slice(&nonce),
                Payload {
                    msg: &plaintext,
                    aad: &aad,
                },
            )
            // The cipher reports no cause; it only fails when the input is absurdly long.
            .map_err(|_: chacha20poly1305::aead::Error| Error::PushRejected)?;
        let mut sealed = Vec::with_capacity(OVERHEAD - TAG_LEN + ciphertext.len());
        sealed.extend_from_slice(&header);
        sealed.extend_from_slice(&nonce);
        sealed.extend_from_slice(&ciphertext);
        Ok(URL_SAFE_NO_PAD.encode(sealed))
    }

    /// Opens a state sealed under this key for `computer`.
    pub fn open(&self, computer: ComputerId, state: &str) -> Result<LiveSummary, Error> {
        let sealed = sealed_bytes(state)?;
        let (header, rest) = sealed.split_at(HEADER_LEN);
        if header[0] != LIVE_VERSION {
            return Err(FormatError::UnsupportedVersion(header[0]).into());
        }
        if header[1] != KIND_COMPUTER {
            return Err(FormatError::Value("the live state's kind").into());
        }
        if header[2..] != self.id {
            return Err(Error::LiveKeyMismatch);
        }
        let (nonce, ciphertext) = rest.split_at(NONCE_LEN);
        let aad = associated_data(header, computer);
        let plaintext = self
            .cipher()
            .decrypt(
                Nonce::from_slice(nonce),
                Payload {
                    msg: ciphertext,
                    aad: &aad,
                },
            )
            .map(Zeroizing::new)
            // The cipher deliberately does not say why it failed.
            .map_err(|_: chacha20poly1305::aead::Error| Error::PushRejected)?;
        serde_json::from_slice(&plaintext).map_err(Error::LiveSummary)
    }

    fn header(&self) -> [u8; HEADER_LEN] {
        let mut header = [LIVE_VERSION, KIND_COMPUTER, 0, 0, 0, 0];
        header[2..].copy_from_slice(&self.id);
        header
    }

    fn cipher(&self) -> ChaCha20Poly1305 {
        ChaCha20Poly1305::new(self.key.as_slice().into())
    }
}

/// The context, the header and the computer: a state moved to another computer's place, or
/// with its header changed, does not open.
fn associated_data(header: &[u8], computer: ComputerId) -> Vec<u8> {
    let mut aad = Vec::with_capacity(CONTEXT.len() + 1 + HEADER_LEN + computer.as_bytes().len());
    aad.extend_from_slice(CONTEXT);
    aad.push(0);
    aad.extend_from_slice(header);
    aad.extend_from_slice(computer.as_bytes());
    aad
}

/// The bytes of a state whose length can hold whole blocks of plaintext.
fn sealed_bytes(state: &str) -> Result<Vec<u8>, Error> {
    const WHAT: &str = "the live state";
    if !(MIN_LIVE_STATE_LEN..=MAX_LIVE_STATE_LEN).contains(&state.len()) {
        return Err(FormatError::Length {
            what: WHAT,
            actual: state.len(),
        }
        .into());
    }
    let sealed = URL_SAFE_NO_PAD.decode(state).map_err(Error::PushEncoding)?;
    let blocks = sealed.len().saturating_sub(OVERHEAD);
    if sealed.len() <= OVERHEAD || !blocks.is_multiple_of(LIVE_PAD) {
        return Err(FormatError::Length {
            what: WHAT,
            actual: state.len(),
        }
        .into());
    }
    Ok(sealed)
}

#[cfg(test)]
impl LiveKey {
    pub(super) fn bytes_for_tests(&self) -> [u8; KEY_LEN] {
        *self.key
    }

    pub(super) fn header_for_tests(&self) -> [u8; HEADER_LEN] {
        self.header()
    }

    pub(super) fn associated_data_for_tests(&self, computer: ComputerId) -> Vec<u8> {
        associated_data(&self.header(), computer)
    }
}
