//! The relay's program, built into the daemon as the bridge's is (`crate::chat::guest`): files of
//! `apps/desktop/guest/codex` and those of the bridge it shares, sent on its input behind a loader
//! that fits any command line, then `init`. `assemble.py` puts together the same for its tests.

use std::sync::LazyLock;

use cm_proto::{Program, TerminalEnv};
use serde_json::{Value, json};

use crate::chat::handle::RoleSpec;
use crate::chat::runner::config::WorktreeLaunch;
use crate::engines::SessionEngine;

macro_rules! guest {
    ($path:literal) => {
        include_str!(concat!("../../../../../apps/desktop/guest/codex/", $path))
    };
}

/// What `python3 -I -c` runs: the first line of its input, a JSON string, as its own program.
pub(crate) const LOADER: &str =
    r#"import json,sys;exec(compile(json.loads(sys.stdin.buffer.readline(1<<22)),"relay","exec"))"#;

/// The guest's files in the order they run as one program, the relay last: each may use what
/// the ones before it define.
pub(crate) const PROGRAM: [(&str, &str); 11] = [
    (
        "../claude-gui/gitrepo.py",
        guest!("../claude-gui/gitrepo.py"),
    ),
    (
        "../claude-gui/worktrees.py",
        guest!("../claude-gui/worktrees.py"),
    ),
    ("../claude-gui/files.py", guest!("../claude-gui/files.py")),
    ("../claude-gui/notes.py", guest!("../claude-gui/notes.py")),
    ("link.py", guest!("link.py")),
    ("outbox.py", guest!("outbox.py")),
    ("images.py", guest!("images.py")),
    ("pictures.py", guest!("pictures.py")),
    ("leftovers.py", guest!("leftovers.py")),
    ("worktrees.py", guest!("worktrees.py")),
    ("relay.py", guest!("relay.py")),
];

static SOURCE: LazyLock<String> = LazyLock::new(|| {
    PROGRAM
        .iter()
        .map(|(_, text)| *text)
        .collect::<Vec<_>>()
        .join("\n")
});

/// The relay's whole program.
pub(crate) fn source() -> &'static str {
    &SOURCE
}

/// What the relay's role is opened with: pipes, no terminal, none of Claude's.
pub(crate) fn role() -> RoleSpec {
    let argv = ["python3", "-I", "-c", LOADER].map(str::to_owned);
    RoleSpec {
        program: Program::Shell {
            argv: Some(argv.into()),
        },
        tty: None,
        env: TerminalEnv::default(),
        clipboard: false,
        sub_session: false,
        server: None,
        own_env: Vec::new(),
        engine: SessionEngine::default(),
    }
}

/// Whose relay it is: a conversation's, or the account's own.
#[derive(Clone, Copy)]
pub(crate) enum RelayRole {
    Chat,
    Account,
}

impl RelayRole {
    fn word(self) -> &'static str {
        match self {
            Self::Chat => "chat",
            Self::Account => "account",
        }
    }
}

/// The first two lines it is given: its program, then `init`. Each ends with a newline. It opens
/// `worktree` before anything else, for the conversation to begin in.
pub(crate) fn opening(
    role: RelayRole,
    cwd: &str,
    images: Option<&str>,
    worktree: Option<&WorktreeLaunch>,
) -> [String; 2] {
    let mut init = json!({
        "type": "init",
        "role": role.word(),
        "cwd": cwd,
        "version": env!("CARGO_PKG_VERSION"),
    });
    if let Some(images) = images {
        init["images"] = json!(images);
    }
    if let Some(worktree) = worktree {
        init["worktree"] = json!({
            "name": worktree.name,
            "base": worktree.base,
            "isExisting": worktree.is_existing,
        });
    }
    [format!("{}\n", Value::from(source())), format!("{init}\n")]
}

/// Where a conversation's relay keeps its images in Linux; `host` is a chat host's id.
pub(crate) fn images_folder(host: &str) -> String {
    format!("~/.cache/cm/codex-images/{host}")
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::chat::runner::config::WorktreeBase;

    #[test]
    fn the_program_and_its_loader_are_the_ones_its_tests_run() {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/desktop/guest/codex");
        let assembled = std::fs::read_to_string(folder.join("assemble.py")).unwrap();
        let files: Vec<&str> = assembled
            .lines()
            .skip_while(|line| *line != "FILES = (")
            .skip(1)
            .take_while(|line| *line != ")")
            .map(|line| line.trim().trim_end_matches(',').trim_matches('"'))
            .collect();
        assert_eq!(files, PROGRAM.map(|(name, _)| name));
        let loader = format!("LOADER = '{LOADER}'");
        assert!(assembled.lines().any(|line| line == loader));
        for (name, text) in PROGRAM {
            let on_disk = std::fs::read_to_string(folder.join(name)).unwrap();
            assert!(text == on_disk, "{name}");
        }
        let starts = source().matches("\nif __name__ == \"__main__\":\n");
        assert_eq!(starts.count(), 1);
    }

    #[test]
    fn the_loader_fits_a_command_line_and_the_program_one_line() {
        assert!(LOADER.len() < 256 && !LOADER.contains('\''));
        let [program, init] = opening(RelayRole::Chat, "/w/app", None, None);
        for line in [&program, &init] {
            assert!(line.ends_with('\n'));
            assert_eq!(line.matches('\n').count(), 1);
        }
        assert!(program.len() < 1 << 22);
        let read: String = serde_json::from_str(&program).unwrap();
        assert!(read == source());
    }

    #[test]
    fn it_is_told_whose_relay_it_is() {
        let init = |role, cwd, images| -> Value {
            let [_, init] = opening(role, cwd, images, None);
            serde_json::from_str(&init).unwrap()
        };
        let version = env!("CARGO_PKG_VERSION");
        let images = images_folder("h1");
        assert_eq!(images, "~/.cache/cm/codex-images/h1");
        assert_eq!(
            init(RelayRole::Chat, "/w/app", Some(images.as_str())),
            json!({
                "type": "init",
                "role": "chat",
                "cwd": "/w/app",
                "images": images,
                "version": version,
            })
        );
        assert_eq!(
            init(RelayRole::Account, "/w", None),
            json!({ "type": "init", "role": "account", "cwd": "/w", "version": version })
        );
    }

    #[test]
    fn it_is_told_which_worktree_to_open() {
        let worktree = |launch: WorktreeLaunch| {
            let [_, init] = opening(RelayRole::Chat, "/w/app", None, Some(&launch));
            let mut init: Value = serde_json::from_str(&init).unwrap();
            init["worktree"].take()
        };
        assert_eq!(
            worktree(WorktreeLaunch::default()),
            json!({ "name": null, "base": "fresh", "isExisting": false })
        );
        assert_eq!(
            worktree(WorktreeLaunch {
                name: Some("fix-login".to_owned()),
                base: WorktreeBase::Head,
                sets_base: true,
                is_existing: true,
            }),
            json!({ "name": "fix-login", "base": "head", "isExisting": true })
        );
    }
}
