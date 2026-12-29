//! Binary payloads carried by Tauri IPC commands.
//!
//! Normally Tauri sends a `Uint8Array` over its custom protocol as [`InvokeBody::Raw`].
//! If any custom-protocol fetch fails, Tauri permanently falls back to `window.ipc.postMessage`,
//! which JSON-encodes `Uint8Array` payloads as an array of byte integers (`InvokeBody::Json`).
//! Commands that take raw bytes accept both forms so typing, pasting, and image actions keep
//! working after a fallback.

use std::borrow::Cow;

use cm_proto::ApiError;
use serde_json::Value;
use tauri::ipc::InvokeBody;

/// Extracts bytes from `body`, accepting both [`InvokeBody::Raw`] (zero-copy) and a JSON array
/// of byte integers produced by Tauri's `postMessage` fallback.
///
/// The size check runs before allocating when decoding a JSON array.
pub(crate) fn decode<'a>(
    body: &'a InvokeBody,
    max_bytes: usize,
    not_bytes: impl Fn() -> ApiError,
    too_large: impl FnOnce() -> ApiError,
) -> Result<Cow<'a, [u8]>, ApiError> {
    match body {
        InvokeBody::Raw(bytes) => {
            if bytes.len() > max_bytes {
                return Err(too_large());
            }
            Ok(Cow::Borrowed(bytes))
        }
        InvokeBody::Json(Value::Array(items)) => {
            if items.len() > max_bytes {
                return Err(too_large());
            }
            let mut bytes = Vec::with_capacity(items.len());
            for item in items {
                let byte = item
                    .as_u64()
                    .and_then(|value| u8::try_from(value).ok())
                    .ok_or_else(&not_bytes)?;
                bytes.push(byte);
            }
            Ok(Cow::Owned(bytes))
        }
        InvokeBody::Json(_) => Err(not_bytes()),
    }
}

#[cfg(test)]
mod tests {
    use cm_proto::ErrorCode;
    use serde_json::json;

    use super::*;

    fn not_bytes() -> ApiError {
        ApiError::invalid_request("not bytes")
    }

    fn too_large() -> ApiError {
        ApiError::invalid_request("too large").with_param("reason", "tooLarge")
    }

    #[test]
    fn borrows_raw_bodies_and_decodes_postmessage_json_byte_arrays() {
        let raw = InvokeBody::Raw(vec![0x1b, 0x5b, 0x41]);
        let decoded = decode(&raw, 16, not_bytes, too_large).unwrap();
        assert!(matches!(decoded, Cow::Borrowed(_)));
        assert_eq!(decoded.as_ref(), &[0x1b, 0x5b, 0x41]);

        let json_bytes = InvokeBody::Json(json!([0, 104, 105, 255]));
        let decoded = decode(&json_bytes, 16, not_bytes, too_large).unwrap();
        assert!(matches!(decoded, Cow::Owned(_)));
        assert_eq!(decoded.as_ref(), &[0, 104, 105, 255]);

        let empty = InvokeBody::Json(json!([]));
        assert_eq!(
            decode(&empty, 16, not_bytes, too_large).unwrap().as_ref(),
            b""
        );
    }

    #[test]
    fn enforces_size_limit_for_both_encodings() {
        for body in [
            InvokeBody::Raw(vec![1, 2, 3, 4]),
            InvokeBody::Json(json!([1, 2, 3, 4])),
        ] {
            let error = decode(&body, 3, not_bytes, too_large).unwrap_err();
            assert_eq!(error.code, ErrorCode::InvalidRequest);
            assert_eq!(error.param("reason"), Some("tooLarge"));
        }
    }

    #[test]
    fn refuses_non_byte_json_payloads() {
        for bad in [json!({}), json!("abc"), json!(42), json!(null)] {
            let error = decode(&InvokeBody::Json(bad), 16, not_bytes, too_large).unwrap_err();
            assert_eq!(error.code, ErrorCode::InvalidRequest);
            assert_eq!(error.message, "not bytes");
        }
        for bad_element in [
            json!([-1]),
            json!([256]),
            json!([1.5]),
            json!(["a"]),
            json!([null]),
        ] {
            let error =
                decode(&InvokeBody::Json(bad_element), 16, not_bytes, too_large).unwrap_err();
            assert_eq!(error.code, ErrorCode::InvalidRequest);
        }
    }
}
