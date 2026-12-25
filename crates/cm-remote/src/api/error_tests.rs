use pretty_assertions::assert_eq;
use serde_json::{Value, json};

use super::*;

const INSTANCE: &str = "0194e3a0-0000-7000-8000-000000000001";

fn account() -> InstanceId {
    INSTANCE.parse().unwrap()
}

fn every_error() -> Vec<(ApiError, ErrorCode, Value)> {
    vec![
        (
            ApiError::NotAllowed {
                capability: PhoneCapability::FullAccess,
            },
            ErrorCode::Forbidden,
            json!({ "code": "notAllowed", "params": { "capability": "fullAccess" } }),
        ),
        (
            ApiError::Busy {
                reason: BusyReason::QueueFull,
            },
            ErrorCode::Busy,
            json!({ "code": "busy", "params": { "reason": "queueFull" } }),
        ),
        (
            ApiError::Busy {
                reason: BusyReason::Expired,
            },
            ErrorCode::Busy,
            json!({ "code": "busy", "params": { "reason": "expired" } }),
        ),
        (
            ApiError::AccountStopped { account: account() },
            ErrorCode::Unavailable,
            json!({ "code": "accountStopped", "params": { "account": INSTANCE } }),
        ),
        (
            ApiError::AccountStarting { account: account() },
            ErrorCode::Unavailable,
            json!({ "code": "accountStarting", "params": { "account": INSTANCE } }),
        ),
        (
            ApiError::NotFound {
                what: Missing::Conversation,
            },
            ErrorCode::NotFound,
            json!({ "code": "notFound", "params": { "what": "conversation" } }),
        ),
        (
            ApiError::NotFound {
                what: Missing::Text,
            },
            ErrorCode::NotFound,
            json!({ "code": "notFound", "params": { "what": "text" } }),
        ),
        (
            ApiError::too_large("bytes", 8 * 1024 * 1024),
            ErrorCode::BadRequest,
            json!({ "code": "tooLarge", "params": { "field": "bytes", "limit": 8_388_608 } }),
        ),
        (
            ApiError::RateLimited {
                retry_after_seconds: 12,
            },
            ErrorCode::Busy,
            json!({ "code": "rateLimited", "params": { "retryAfterSeconds": 12 } }),
        ),
        (
            ApiError::unsupported("unqueue"),
            ErrorCode::BadRequest,
            json!({ "code": "unsupported", "params": { "what": "unqueue" } }),
        ),
        (
            ApiError::UnknownMethod {
                method: "terminal.attach".to_owned(),
            },
            ErrorCode::UnknownMethod,
            json!({ "code": "unknownMethod", "params": { "method": "terminal.attach" } }),
        ),
        (
            ApiError::invalid("key"),
            ErrorCode::BadRequest,
            json!({ "code": "invalid", "params": { "field": "key" } }),
        ),
        (
            ApiError::UploadOffset { expected: 131_072 },
            ErrorCode::BadRequest,
            json!({ "code": "uploadOffset", "params": { "expected": 131_072 } }),
        ),
        (
            ApiError::UploadHash,
            ErrorCode::BadRequest,
            json!({ "code": "uploadHash" }),
        ),
        (
            ApiError::ChatArchived,
            ErrorCode::NotFound,
            json!({ "code": "chatArchived" }),
        ),
        (
            ApiError::Internal,
            ErrorCode::Internal,
            json!({ "code": "internal" }),
        ),
    ]
}

#[test]
fn each_error_has_its_category_and_its_pinned_shape() {
    for (error, category, shape) in every_error() {
        let remote = error.to_remote();
        assert_eq!(remote.code, category, "{error:?}");
        let message: Value = serde_json::from_str(&remote.message).unwrap();
        assert_eq!(message, shape);
        assert_eq!(ApiError::from_remote(&remote), error);
    }
}

#[test]
fn an_error_from_a_newer_computer_keeps_its_category() {
    let newer = RemoteError {
        code: ErrorCode::Unavailable,
        message: r#"{"code":"licenceExpired","params":{"since":"2027"}}"#.to_owned(),
    };
    assert_eq!(
        ApiError::from_remote(&newer),
        ApiError::Unrecognized {
            category: ErrorCode::Unavailable
        }
    );
    let sentence = RemoteError {
        code: ErrorCode::Other(400),
        message: "not JSON".to_owned(),
    };
    assert_eq!(
        ApiError::from_remote(&sentence),
        ApiError::Unrecognized {
            category: ErrorCode::Other(400)
        }
    );
    let unknown_value = RemoteError {
        code: ErrorCode::Busy,
        message: r#"{"code":"busy","params":{"reason":"thermal"}}"#.to_owned(),
    };
    assert_eq!(
        ApiError::from_remote(&unknown_value),
        ApiError::Busy {
            reason: BusyReason::Unknown
        }
    );
}

#[test]
fn a_busy_answer_of_the_channel_itself_reads_as_too_many_requests() {
    let serving = RemoteError {
        code: ErrorCode::Busy,
        message: String::new(),
    };
    assert_eq!(
        ApiError::from_remote(&serving),
        ApiError::Busy {
            reason: BusyReason::Requests
        }
    );
}

#[test]
fn a_message_never_exceeds_what_the_channel_carries() {
    let long = ApiError::unsupported(&"x".repeat(MAX_ERROR_MESSAGE_LEN));
    let remote = long.to_remote();
    assert_eq!(remote.code, ErrorCode::BadRequest);
    assert!(remote.message.is_empty());
}
