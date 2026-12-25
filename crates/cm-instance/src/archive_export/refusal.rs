//! Why the isolated copier refused: `{"complete":false,"error":"<code>","tool":"<tool>",
//! "status":<exit status>,"cause":"<cause>"}`, the names from the copier's fixed vocabularies
//! (`vocabulary.rs`).

use super::vocabulary;
use crate::error::InstanceError;

/// What a failed export reports when the copier found the Linux file system itself damaged.
const DAMAGED_ACTION: &str = "reading the Linux file system";

/// Codes that prove the Linux file system is damaged: it records errors itself, or e2fsck
/// found errors in it. A replay that could not run proves nothing and is not among them.
const DAMAGED: &[&str] = &["source_filesystem_errors", "source_filesystem_damaged"];

/// What a failed export reports when a tool the copier ran found no room left to write.
const NO_ROOM_ACTION: &str = "writing the exported disk";

/// Codex's sign-in is where nothing can be left out of a copy.
const SIGN_IN_IN_KEYRING: &str = "codex_sign_in_in_keyring";

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Refusal {
    pub code: &'static str,
    pub tool: Option<&'static str>,
    /// The failed tool's exit status, negative when a signal ended it.
    pub status: Option<i64>,
    /// What the failed tool's error output said.
    pub cause: Option<&'static str>,
}

impl Refusal {
    /// The worker is not trusted: its names are kept only when they are in the copier's
    /// vocabulary and read as `other` otherwise, so nothing it chose can reach the log.
    pub fn parse(output: &[u8]) -> Option<Self> {
        let answer: serde_json::Value = serde_json::from_slice(output).ok()?;
        if answer.get("schema")?.as_u64()? != 1 || answer.get("complete")?.as_bool()? {
            return None;
        }
        Some(Self {
            code: vocabulary::code(answer.get("error")?.as_str()?),
            tool: answer
                .get("tool")
                .and_then(serde_json::Value::as_str)
                .map(vocabulary::tool),
            status: answer
                .get("status")
                .and_then(serde_json::Value::as_i64)
                .filter(|status| (-64..=255).contains(status)),
            cause: answer
                .get("cause")
                .and_then(serde_json::Value::as_str)
                .map(vocabulary::cause),
        })
    }

    /// Logs the refusal and turns it into the export's error.
    pub fn into_error(self, step: &'static str) -> InstanceError {
        tracing::warn!(
            step,
            code = self.code,
            tool = self.tool,
            status = self.status,
            cause = self.cause,
            "the isolated disk copier refused"
        );
        if self.code == SIGN_IN_IN_KEYRING {
            return InstanceError::CodexSignInInKeyring;
        }
        let action = if DAMAGED.contains(&self.code) {
            DAMAGED_ACTION
        } else if self.cause == Some("no_space") {
            NO_ROOM_ACTION
        } else {
            "excluding conversations from the exported disk"
        };
        InstanceError::GuestCommand {
            action,
            detail: self.code.to_owned(),
        }
    }
}

/// Whether an export failed because the account's Linux file system is damaged.
pub fn export_found_damaged_disk(error: &InstanceError) -> bool {
    matches!(
        error,
        InstanceError::GuestCommand {
            action: DAMAGED_ACTION,
            ..
        }
    )
}

/// Whether a tool the copier ran said there was no room left to write.
pub(super) fn ran_out_of_room(error: &InstanceError) -> bool {
    matches!(
        error,
        InstanceError::GuestCommand {
            action: NO_ROOM_ACTION,
            ..
        }
    )
}

#[cfg(test)]
mod tests {
    use std::io::{self, Write};
    use std::sync::{Arc, Mutex};

    use super::*;

    fn parse(value: serde_json::Value) -> Option<Refusal> {
        Refusal::parse(format!("{value}\n").as_bytes())
    }

    #[derive(Clone)]
    struct Buffer(Arc<Mutex<Vec<u8>>>);

    impl Write for Buffer {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn logs_the_code_and_tool_and_nothing_else_the_worker_printed() {
        let buffer = Buffer(Arc::default());
        let writer = buffer.clone();
        let subscriber = tracing_subscriber::fmt()
            .without_time()
            .with_ansi(false)
            .with_writer(move || writer.clone())
            .finish();
        let answer = serde_json::json!({"schema": 1, "complete": false,
            "error": "filesystem_tool_failed", "tool": "mkfs.ext4", "status": 1,
            "cause": "io_error", "detail": "/home/private-name/secret"});
        tracing::subscriber::with_default(subscriber, || {
            Refusal::parse(answer.to_string().as_bytes())
                .unwrap()
                .into_error("run-copier");
        });
        let logged = String::from_utf8(buffer.0.lock().unwrap().clone()).unwrap();
        assert!(
            logged.contains("the isolated disk copier refused"),
            "{logged}"
        );
        assert!(logged.contains("step=\"run-copier\""), "{logged}");
        assert!(
            logged.contains("code=\"filesystem_tool_failed\""),
            "{logged}"
        );
        assert!(logged.contains("tool=\"mkfs.ext4\""), "{logged}");
        assert!(logged.contains("status=1"), "{logged}");
        assert!(logged.contains("cause=\"io_error\""), "{logged}");
        assert!(!logged.contains("private-name"), "{logged}");
    }

    #[test]
    fn reads_the_code_and_tool_of_a_refusal() {
        assert_eq!(
            parse(serde_json::json!({"schema": 1, "complete": false,
                "error": "unsupported_ext4_features", "tool": "dumpe2fs"})),
            Some(Refusal {
                code: "unsupported_ext4_features",
                tool: Some("dumpe2fs"),
                status: None,
                cause: None,
            })
        );
        assert_eq!(
            parse(serde_json::json!({"schema": 1, "complete": false, "error": "root_required"})),
            Some(Refusal {
                code: "root_required",
                tool: None,
                status: None,
                cause: None,
            })
        );
        assert_eq!(
            parse(serde_json::json!({"schema": 1, "complete": false,
                "error": "filesystem_tool_failed", "tool": "mkfs.ext4", "status": 1,
                "cause": "in_use"})),
            Some(Refusal {
                code: "filesystem_tool_failed",
                tool: Some("mkfs.ext4"),
                status: Some(1),
                cause: Some("in_use"),
            })
        );
    }

    #[test]
    fn keeps_only_a_plausible_exit_status_and_a_known_cause() {
        let refusal = |status: serde_json::Value, cause: serde_json::Value| {
            parse(serde_json::json!({"schema": 1, "complete": false,
                "error": "filesystem_tool_failed", "tool": "mkfs.ext4",
                "status": status, "cause": cause}))
            .unwrap()
        };
        assert_eq!(
            refusal(serde_json::json!(-9), serde_json::json!("io_error")).status,
            Some(-9)
        );
        for odd in [
            serde_json::json!(256),
            serde_json::json!(-65),
            serde_json::json!(1.5),
            serde_json::json!("1"),
            serde_json::json!(u64::MAX),
        ] {
            assert_eq!(
                refusal(odd.clone(), serde_json::json!(null)).status,
                None,
                "{odd}"
            );
        }
        assert_eq!(
            refusal(serde_json::json!(1), serde_json::json!("/home/user/secret")).cause,
            Some("other")
        );
        assert_eq!(
            refusal(serde_json::json!(1), serde_json::json!(7)).cause,
            None
        );
    }

    #[test]
    fn keeps_nothing_the_worker_chose_outside_the_vocabulary() {
        for odd in [
            serde_json::json!({"schema": 1, "complete": true, "error": "root_required"}),
            serde_json::json!({"schema": 2, "complete": false, "error": "root_required"}),
            serde_json::json!({"complete": false, "error": "root_required"}),
            serde_json::json!({"schema": 1, "complete": false}),
            serde_json::json!({"schema": 1, "complete": false, "error": 7}),
            serde_json::json!(["root_required"]),
        ] {
            assert_eq!(parse(odd.clone()), None, "not a refusal: {odd}");
        }
        assert_eq!(Refusal::parse(b"not json"), None);
        for code in [
            "",
            "/home/user/secret",
            "Root_required",
            "made_up_but_well_formed",
        ] {
            assert_eq!(
                parse(serde_json::json!({"schema": 1, "complete": false,
                    "error": code, "tool": "rm -rf /"})),
                Some(Refusal {
                    code: "other",
                    tool: Some("other"),
                    status: None,
                    cause: None,
                }),
                "{code}"
            );
        }
    }

    #[test]
    fn tells_a_damaged_file_system_from_an_unsupported_disk() {
        let error = |code: &'static str| {
            Refusal {
                code,
                tool: None,
                status: None,
                cause: None,
            }
            .into_error("run-copier")
        };
        for code in DAMAGED {
            assert!(export_found_damaged_disk(&error(code)), "{code}");
        }
        for code in [
            "unsupported_ext4_features",
            "source_filesystem_not_clean",
            "source_check_failed",
            "source_recovery_failed",
            "source_recovery_incomplete",
            "source_recovery_no_room",
            "source_recovery_unavailable",
            "filesystem_tool_failed",
            "other",
        ] {
            assert!(!export_found_damaged_disk(&error(code)), "{code}");
        }
        assert!(!export_found_damaged_disk(&InstanceError::Busy(
            "stop Linux"
        )));
        assert!(matches!(
            error("unsupported_ext4_features"),
            InstanceError::GuestCommand { detail, .. } if detail == "unsupported_ext4_features"
        ));
    }

    #[test]
    fn names_a_codex_sign_in_that_would_go_along() {
        let answer = serde_json::json!({"schema": 1, "complete": false,
            "error": "codex_sign_in_in_keyring"});
        let error = parse(answer).unwrap().into_error("identify-sign-in");
        assert!(matches!(error, InstanceError::CodexSignInInKeyring));
        assert!(!export_found_damaged_disk(&error) && !ran_out_of_room(&error));
    }

    #[test]
    fn tells_a_tool_that_found_no_room_from_other_failures() {
        let error = |code: &'static str, cause: Option<&'static str>| {
            Refusal {
                code,
                tool: Some("mkfs.ext4"),
                status: Some(1),
                cause,
            }
            .into_error("run-copier")
        };
        let full = error("filesystem_tool_failed", Some("no_space"));
        assert!(ran_out_of_room(&full));
        assert!(!export_found_damaged_disk(&full));
        assert!(matches!(
            full,
            InstanceError::GuestCommand { detail, .. } if detail == "filesystem_tool_failed"
        ));
        for cause in [None, Some("io_error"), Some("not_permitted"), Some("other")] {
            assert!(
                !ran_out_of_room(&error("filesystem_tool_failed", cause)),
                "{cause:?}"
            );
        }
        assert!(
            export_found_damaged_disk(&error("source_filesystem_damaged", Some("no_space"))),
            "a damaged file system is named as such"
        );
        assert!(!ran_out_of_room(&InstanceError::Busy("stop Linux")));
    }
}
