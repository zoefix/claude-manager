//! HMAC-SHA256 (RFC 2104) and HKDF-SHA256 (RFC 5869) over `sha2`, which this crate already
//! uses: the workspace has no `hkdf`, and the Live Activity needs only two short outputs.

use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

const BLOCK_LEN: usize = 64;
const HASH_LEN: usize = 32;

/// HMAC-SHA256 of the concatenated `parts` under `key`.
pub(super) fn hmac_sha256(key: &[u8], parts: &[&[u8]]) -> Zeroizing<[u8; HASH_LEN]> {
    let mut block = Zeroizing::new([0u8; BLOCK_LEN]);
    if key.len() > BLOCK_LEN {
        block[..HASH_LEN].copy_from_slice(&Sha256::digest(key));
    } else {
        block[..key.len()].copy_from_slice(key);
    }
    let mut pad = Zeroizing::new([0u8; BLOCK_LEN]);
    for (padded, byte) in pad.iter_mut().zip(block.iter()) {
        *padded = byte ^ 0x36;
    }
    let mut inner = Sha256::new();
    inner.update(pad.as_slice());
    for part in parts {
        inner.update(part);
    }
    let mut inner_hash = Zeroizing::new([0u8; HASH_LEN]);
    inner_hash.copy_from_slice(&inner.finalize());
    for (padded, byte) in pad.iter_mut().zip(block.iter()) {
        *padded = byte ^ 0x5c;
    }
    let mut outer = Sha256::new();
    outer.update(pad.as_slice());
    outer.update(inner_hash.as_slice());
    let mut mac = Zeroizing::new([0u8; HASH_LEN]);
    mac.copy_from_slice(&outer.finalize());
    mac
}

/// HKDF-SHA256 of `ikm` into `out`, at most 255 hash lengths. An empty `salt` is the hash length
/// of zeros, as RFC 5869 says.
pub(super) fn hkdf_sha256(ikm: &[u8], salt: &[u8], info: &[u8], out: &mut [u8]) {
    debug_assert!(out.len() <= 255 * HASH_LEN);
    let prk = hmac_sha256(salt, &[ikm]);
    let mut previous: Option<Zeroizing<[u8; HASH_LEN]>> = None;
    for (index, chunk) in out.chunks_mut(HASH_LEN).enumerate() {
        // At most 255 chunks, as asserted above.
        let counter = [u8::try_from(index + 1).unwrap_or(u8::MAX)];
        let block = match &previous {
            Some(previous) => hmac_sha256(prk.as_slice(), &[previous.as_slice(), info, &counter]),
            None => hmac_sha256(prk.as_slice(), &[info, &counter]),
        };
        chunk.copy_from_slice(&block[..chunk.len()]);
        previous = Some(block);
    }
}
