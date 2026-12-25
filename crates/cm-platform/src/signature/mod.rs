//! Reading a program's code signature with `codesign`.

mod entitlements;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use thiserror::Error;

use self::entitlements::parse_entitlements;
use crate::bounded::{CommandError, CommandOutput, run_bounded};

const CODESIGN: &str = "/usr/bin/codesign";
const MAX_OUTPUT: usize = 1024 * 1024;

/// A program's code signature, as `codesign` reports it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodeSignature {
    /// Signed without an identity (`codesign --sign -`), shown as `Signature=adhoc`.
    pub is_adhoc: bool,
    /// Top-level entitlement keys. Boolean values as `Some(bool)`; any other value type as
    /// `None`.
    pub entitlements: BTreeMap<String, Option<bool>>,
}

#[derive(Debug, Error)]
pub enum SignatureError {
    #[error("{} is not signed", .0.display())]
    NotSigned(PathBuf),
    /// codesign failed for another reason, such as a missing file, or printed something
    /// unexpected.
    #[error("could not read the signature of {}", .0.display())]
    Unreadable(PathBuf),
    #[error("could not run codesign")]
    Run(#[source] CommandError),
}

/// Runs `codesign -d --verbose=2 --entitlements - --xml -- <program>`, waiting at most
/// `timeout` and keeping at most 1 MiB of each output stream. Blocking.
pub fn code_signature(program: &Path, timeout: Duration) -> Result<CodeSignature, SignatureError> {
    let mut command = Command::new(CODESIGN);
    // `--` keeps a path that starts with `-` from being read as an option.
    command
        .args(["-d", "--verbose=2", "--entitlements", "-", "--xml", "--"])
        .arg(program);
    let output = run_bounded(command, timeout, MAX_OUTPUT).map_err(SignatureError::Run)?;
    parse_output(program, &output)
}

/// codesign describes the signature on stderr and prints the entitlements on stdout.
fn parse_output(program: &Path, output: &CommandOutput) -> Result<CodeSignature, SignatureError> {
    let report = String::from_utf8_lossy(&output.stderr);
    let unreadable = || SignatureError::Unreadable(program.to_owned());
    if !output.status.success() {
        return Err(if is_unsigned(&report) {
            SignatureError::NotSigned(program.to_owned())
        } else {
            unreadable()
        });
    }
    Ok(CodeSignature {
        is_adhoc: parse_is_adhoc(&report).ok_or_else(unreadable)?,
        entitlements: parse_entitlements(&output.stdout).ok_or_else(unreadable)?,
    })
}

/// codesign prints this in English whatever the user's language.
fn is_unsigned(report: &str) -> bool {
    report
        .lines()
        .any(|line| line.ends_with("code object is not signed at all"))
}

/// `Signature=adhoc` marks an ad-hoc signature and `Signature size=…` one made with an
/// identity; `None` when the report shows neither.
fn parse_is_adhoc(report: &str) -> Option<bool> {
    report
        .lines()
        .find_map(|line| match line.strip_prefix("Signature")? {
            "=adhoc" => Some(true),
            rest => rest.starts_with(" size=").then_some(false),
        })
}

#[cfg(test)]
mod tests {
    use std::os::unix::process::ExitStatusExt;
    use std::process::ExitStatus;

    use super::*;

    const TIMEOUT: Duration = Duration::from_secs(30);
    /// What codesign prints for a program whose only entitlement is virtualization.
    const VIRTUALIZATION_PLIST: &str = concat!(
        r#"<?xml version="1.0" encoding="UTF-8"?>"#,
        r#"<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "#,
        r#""https://www.apple.com/DTDs/PropertyList-1.0.dtd">"#,
        r#"<plist version="1.0"><dict>"#,
        "<key>com.apple.security.virtualization</key><true/>",
        "</dict></plist>\n",
    );
    const ADHOC_REPORT: &str = concat!(
        "Executable=/Applications/Example.app/Contents/MacOS/helper\n",
        "Identifier=helper\n",
        "Format=Mach-O thin (arm64)\n",
        "CodeDirectory v=20400 size=1517 flags=0x2(adhoc) hashes=36+7 location=embedded\n",
        "Signature=adhoc\n",
        "Info.plist=not bound\n",
        "TeamIdentifier=not set\n",
        "Sealed Resources=none\n",
        "Internal requirements count=0 size=12\n",
    );
    /// A Rust program as the linker signs it.
    const LINKER_SIGNED_REPORT: &str = concat!(
        "Executable=/tmp/target/debug/helper\n",
        "Identifier=helper\n",
        "Format=Mach-O thin (arm64)\n",
        "CodeDirectory v=20400 size=16374 flags=0x20002(adhoc,linker-signed) ",
        "hashes=508+0 location=embedded\n",
        "Signature=adhoc\n",
        "Info.plist=not bound\n",
        "TeamIdentifier=not set\n",
        "Sealed Resources=none\n",
        "Internal requirements=none\n",
    );
    /// `/bin/ls`, signed by Apple.
    const IDENTITY_REPORT: &str = concat!(
        "Executable=/bin/ls\n",
        "Identifier=com.apple.ls\n",
        "Format=Mach-O universal (x86_64 arm64e arm64e.x1)\n",
        "CodeDirectory v=20400 size=325 flags=0x0(none) hashes=5+2 location=embedded\n",
        "Platform identifier=26\n",
        "Signature size=4202\n",
        "Authority=macOS Software Signing\n",
        "Authority=Apple Code Signing Certification Authority\n",
        "Authority=Apple Root CA\n",
        "Signed Time=Aug 8, 2026 at 1:31:18 PM\n",
        "Info.plist=not bound\n",
        "TeamIdentifier=not set\n",
        "Sealed Resources=none\n",
        "Internal requirements count=1 size=60\n",
        "Total signatures=1\n",
        "Chosen signature=1\n",
    );

    fn parse(exit_code: i32, stderr: &str, stdout: &str) -> Result<CodeSignature, SignatureError> {
        let output = CommandOutput {
            // A raw wait status keeps the exit code in its second byte.
            status: ExitStatus::from_raw(exit_code << 8),
            stdout: stdout.as_bytes().to_vec(),
            stderr: stderr.as_bytes().to_vec(),
        };
        parse_output(Path::new("/tmp/helper"), &output)
    }

    fn virtualization_only() -> BTreeMap<String, Option<bool>> {
        BTreeMap::from([("com.apple.security.virtualization".to_owned(), Some(true))])
    }

    #[test]
    fn reads_an_adhoc_signature_with_entitlements() {
        let signature = parse(0, ADHOC_REPORT, VIRTUALIZATION_PLIST).unwrap();
        assert!(signature.is_adhoc);
        assert_eq!(signature.entitlements, virtualization_only());
    }

    #[test]
    fn a_linker_signed_program_has_no_entitlements() {
        let signature = parse(0, LINKER_SIGNED_REPORT, "").unwrap();
        assert!(signature.is_adhoc);
        assert!(signature.entitlements.is_empty());
    }

    #[test]
    fn identity_signatures_are_not_adhoc() {
        let signature = parse(0, IDENTITY_REPORT, VIRTUALIZATION_PLIST).unwrap();
        assert!(!signature.is_adhoc);
        assert_eq!(signature.entitlements, virtualization_only());
    }

    #[test]
    fn classifies_codesign_failures() {
        let unsigned = parse(1, "/tmp/helper: code object is not signed at all\n", "");
        assert!(matches!(unsigned, Err(SignatureError::NotSigned(_))));
        let unreadable = [
            (1, "/tmp/helper: No such file or directory\n", ""),
            (0, "Executable=/tmp/helper\n", ""),
            (0, "Executable=/tmp/helper\nSignature=something new\n", ""),
            (0, ADHOC_REPORT, "<plist><dict>"),
        ];
        for (exit_code, report, entitlements) in unreadable {
            let result = parse(exit_code, report, entitlements);
            let is_unreadable = matches!(result, Err(SignatureError::Unreadable(_)));
            assert!(is_unreadable, "{report}{entitlements}");
        }
    }

    /// A copy of `/bin/ls` that a test may re-sign.
    fn copy_of_ls(dir: &Path) -> PathBuf {
        let program = dir.join("ls");
        std::fs::copy("/bin/ls", &program).unwrap();
        program
    }

    fn run_codesign(command: &mut Command) {
        let output = crate::std_child_output(command).unwrap();
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{stderr}");
    }

    #[cfg_attr(target_os = "linux", ignore = "macOS only: runs codesign")]
    #[test]
    fn reads_a_real_adhoc_signature() {
        let dir = tempfile::TempDir::new().unwrap();
        let program = copy_of_ls(dir.path());
        let entitlements = dir.path().join("entitlements.plist");
        std::fs::write(&entitlements, VIRTUALIZATION_PLIST).unwrap();
        run_codesign(
            Command::new(CODESIGN)
                .args(["--force", "--sign", "-", "--entitlements"])
                .args([&entitlements, &program]),
        );

        let signature = code_signature(&program, TIMEOUT).unwrap();
        assert!(signature.is_adhoc);
        assert_eq!(signature.entitlements, virtualization_only());
    }

    #[cfg_attr(target_os = "linux", ignore = "macOS only: runs codesign")]
    #[test]
    fn reports_a_real_unsigned_program() {
        let dir = tempfile::TempDir::new().unwrap();
        let program = copy_of_ls(dir.path());
        run_codesign(
            Command::new(CODESIGN)
                .arg("--remove-signature")
                .arg(&program),
        );

        let error = code_signature(&program, TIMEOUT).unwrap_err();
        let is_not_signed = matches!(&error, SignatureError::NotSigned(path) if *path == program);
        assert!(is_not_signed, "{error:?}");
    }

    #[cfg_attr(target_os = "linux", ignore = "macOS only: runs codesign")]
    #[test]
    fn a_missing_program_is_unreadable() {
        let dir = tempfile::TempDir::new().unwrap();
        let error = code_signature(&dir.path().join("missing"), TIMEOUT).unwrap_err();
        assert!(matches!(error, SignatureError::Unreadable(_)), "{error:?}");
    }
}
