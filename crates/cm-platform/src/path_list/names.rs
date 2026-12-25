//! Names of things on disk: the terminal commands' files, the temporary files made next to
//! them, and the app folder the installer recorded.

const MAX_INSTALL_DIR_LEN: usize = 1024;
const TEMPORARY_INFIX: &str = ".claude-manager-";
/// A copy being written, before it is renamed into place.
pub(crate) const NEW: &str = "new";
/// A replaced copy that was still running, waiting to be deleted.
pub(crate) const RETIRED: &str = "retired";

/// The command whose file is `file_name` (`cm.exe`, `claude-manager.exe`, `claudeN.exe` or
/// `codexN.exe`, in any case), in lowercase and without `.exe`.
pub(crate) fn command_name(file_name: &str) -> Option<String> {
    let split = file_name.len().checked_sub(4)?;
    let (stem, extension) = (file_name.get(..split)?, file_name.get(split..)?);
    if !extension.eq_ignore_ascii_case(".exe") {
        return None;
    }
    let stem = stem.to_ascii_lowercase();
    (cm_model::is_command_name(&stem) || stem == "cm" || stem == "claude-manager").then_some(stem)
}

/// A hidden name for a temporary file next to the command file `file_name`.
pub(crate) fn temporary_name(file_name: &str, purpose: &str, suffix: &str) -> String {
    format!(".{file_name}{TEMPORARY_INFIX}{purpose}-{suffix}")
}

/// Whether `file_name` is a temporary file [`temporary_name`] makes for a command file.
pub(crate) fn is_leftover(file_name: &str) -> bool {
    let Some((command, rest)) = file_name
        .strip_prefix('.')
        .and_then(|name| name.split_once(TEMPORARY_INFIX))
    else {
        return false;
    };
    let suffix = [NEW, RETIRED].iter().find_map(|purpose| {
        rest.strip_prefix(purpose)
            .and_then(|rest| rest.strip_prefix('-'))
    });
    command_name(command).is_some()
        && suffix.is_some_and(|suffix| {
            !suffix.is_empty()
                && suffix
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || byte == b'-')
        })
}

/// The app folder an installer recorded, when it is a plain absolute folder on a drive such
/// as `D:\Claude Manager`, without a trailing separator.
pub(crate) fn install_location(value: &str) -> Option<&str> {
    let value = value.trim_end_matches('\\');
    let bytes = value.as_bytes();
    let is_drive_path =
        bytes.len() > 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && bytes[2] == b'\\';
    if !is_drive_path || value.len() > MAX_INSTALL_DIR_LEN {
        return None;
    }
    let rest = &value[3..];
    let is_plain = !rest.chars().any(|character| {
        character.is_control() || matches!(character, '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
    }) && rest
        .split('\\')
        .all(|segment| !segment.is_empty() && segment != "." && segment != "..");
    is_plain.then_some(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_command_files_in_any_case() {
        let cases = [
            ("cm.exe", Some("cm")),
            ("CM.EXE", Some("cm")),
            ("claude-manager.exe", Some("claude-manager")),
            ("Claude-Manager.Exe", Some("claude-manager")),
            ("claude1.exe", Some("claude1")),
            ("CLAUDE12.exe", Some("claude12")),
            ("claude007.EXE", Some("claude007")),
            ("Codex2.exe", Some("codex2")),
            ("codex.exe", None),
            ("codexy.exe", None),
            ("claude.exe", None),
            ("claudex.exe", None),
            ("claude1", None),
            ("cm", None),
            ("cm.exe.bak", None),
            ("cm.com", None),
            ("tool.exe", None),
            (".exe", None),
            ("claude\u{661}.exe", None),
            ("\u{e9}.exe", None),
            ("", None),
        ];
        for (file, expected) in cases {
            assert_eq!(command_name(file).as_deref(), expected, "{file:?}");
        }
    }

    #[test]
    fn recognizes_its_own_temporary_files_only() {
        let new = temporary_name("claude1.exe", NEW, "4242-17");
        assert_eq!(new, ".claude1.exe.claude-manager-new-4242-17");
        assert!(is_leftover(&new));
        assert!(is_leftover(&temporary_name("CM.exe", RETIRED, "1-2")));
        assert!(is_leftover(".claude-manager.exe.claude-manager-retired-9"));
        for other in [
            "claude1.exe.claude-manager-new-1",
            ".claude1.exe.claude-manager-new-",
            ".claude1.exe.claude-manager-new-x",
            ".claude1.exe.claude-manager-old-1",
            ".claude1.exe.claude-manager-edit-1",
            ".tool.exe.claude-manager-new-1",
            ".claude1.claude-manager-new-1",
            ".claude1.exe.claude-manager-newer-1",
            "claude1.exe",
            "",
        ] {
            assert!(!is_leftover(other), "{other:?}");
        }
    }

    #[test]
    fn accepts_only_plain_install_folders_on_a_drive() {
        let cases = [
            (r"D:\Claude Manager", Some(r"D:\Claude Manager")),
            (
                r"C:\Program Files\Claude Manager\",
                Some(r"C:\Program Files\Claude Manager"),
            ),
            (r"e:\apps\cm\\", Some(r"e:\apps\cm")),
            (r"D:\", None),
            ("D:", None),
            (r"D:Claude Manager", None),
            (r"\\?\D:\Claude Manager", None),
            (r"\\server\share\Claude Manager", None),
            (r"\Claude Manager", None),
            ("D:/Claude Manager", None),
            (r"D:\Claude Manager\..\Windows", None),
            (r"D:\.\Claude Manager", None),
            (r"D:\a\\b", None),
            (r#""D:\Claude Manager""#, None),
            ("D:\\Claude\nManager", None),
            (r"D:\a:b", None),
            (r"1:\a", None),
            ("", None),
        ];
        for (value, expected) in cases {
            assert_eq!(install_location(value), expected, "{value:?}");
        }
        let long = format!(r"D:\{}", "x".repeat(1021));
        assert_eq!(install_location(&long), Some(long.as_str()));
        assert_eq!(install_location(&format!("{long}x")), None);
    }
}
