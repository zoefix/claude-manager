//! How a command reads to a shell, as far as approvals need it: whether it is one program with
//! plain words, and which words those are. Anything else is asked about.

/// What makes a command more than one program with its words: `;|&$()<>`, a backquote, a new
/// line.
const SYNTAX: [char; 11] = [';', '|', '&', '$', '(', ')', '<', '>', '`', '\n', '\r'];

/// What a shell changes a word with: quotes, escapes, patterns of files, the home folder.
const CHANGED: [char; 10] = ['\'', '"', '\\', '*', '?', '[', ']', '{', '}', '~'];

/// Programs that run whatever they are given: a rule that names one would let anything through.
pub(super) const RUNNERS: [&str; 44] = [
    "sh",
    "bash",
    "zsh",
    "dash",
    "ksh",
    "fish",
    "csh",
    "tcsh",
    "python",
    "python2",
    "python3",
    "node",
    "deno",
    "bun",
    "perl",
    "ruby",
    "php",
    "lua",
    "osascript",
    "pwsh",
    "powershell",
    "env",
    "sudo",
    "su",
    "doas",
    "xargs",
    "eval",
    "exec",
    "nohup",
    "nice",
    "time",
    "timeout",
    "watch",
    "command",
    "busybox",
    "tsx",
    "ts-node",
    "npx",
    "pnpx",
    "bunx",
    "uvx",
    "ssh",
    "open",
    "find",
];

/// The interpreters a command may name a project's script with.
const INTERPRETERS: [&str; 3] = ["bash", "sh", "python3"];

pub(super) fn has_syntax(command: &str) -> bool {
    command.contains(SYNTAX)
}

/// The words of a command that is one program with plain words; `None` for any other.
pub(super) fn plain_words(command: &str) -> Option<Vec<&str>> {
    if has_syntax(command) || command.contains(CHANGED) {
        return None;
    }
    let words: Vec<&str> = command.split_whitespace().collect();
    (!words.is_empty()).then_some(words)
}

/// The program's name without its folder: `/usr/bin/python3` is `python3`.
pub(super) fn program_name(word: &str) -> &str {
    word.rsplit('/').next().unwrap_or(word)
}

/// Whether `word` names a program that runs whatever it is given, by name or by path.
pub(super) fn is_runner(word: &str) -> bool {
    let name = program_name(word);
    RUNNERS.contains(&name)
        || name.strip_prefix("python").is_some_and(|version| {
            version
                .chars()
                .all(|character| character.is_ascii_digit() || character == '.')
        })
}

/// The file a command runs as a project's script, as it names it: `bash`, `sh` or `python3`
/// with a file, or `./file`, then its arguments.
pub(super) fn script_of(command: &str) -> Option<&str> {
    script_in(&plain_words(command)?)
}

fn script_in<'a>(words: &[&'a str]) -> Option<&'a str> {
    let first = *words.first()?;
    if INTERPRETERS.contains(&first) {
        let file = *words.get(1)?;
        return (!file.starts_with('-')).then_some(file);
    }
    (first.starts_with("./") && first.len() > 2).then_some(first)
}

/// Whether any program of the command runs a script the way [`script_of`] reads one, also
/// after `;`, `&&`, a pipe or a parenthesis: then what it runs cannot be told from its words.
pub(in crate::crew) fn runs_script(command: &str) -> bool {
    command
        .split(|character: char| SYNTAX.contains(&character))
        .any(|part| {
            let words: Vec<&str> = part
                .split_whitespace()
                .map(|word| word.trim_matches(['\'', '"']))
                .collect();
            script_in(&words).is_some()
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_one_program_with_plain_words_has_words() {
        assert_eq!(
            plain_words(" ls  -l /data "),
            Some(vec!["ls", "-l", "/data"])
        );
        for command in [
            "ls; rm x",
            "ls && rm x",
            "cat a | sh",
            "echo $HOME",
            "echo `id`",
            "cat < a",
            "ls\nrm x",
            "cat 'a b'",
            "cat a\\ b",
            "ls *.rs",
            "cat ~/x",
            "ls {a,b}",
            "",
        ] {
            assert_eq!(plain_words(command), None, "{command}");
        }
    }

    #[test]
    fn a_script_is_named_by_an_interpreter_or_by_its_folder() {
        assert_eq!(script_of("bash scripts/check.sh"), Some("scripts/check.sh"));
        assert_eq!(script_of("sh check.sh --fast"), Some("check.sh"));
        assert_eq!(
            script_of("python3 tools/lint.py a b"),
            Some("tools/lint.py")
        );
        assert_eq!(script_of("./check.sh"), Some("./check.sh"));
        for command in [
            "bash -c ls",
            "bash",
            "python3 -m pytest",
            "./",
            "zsh check.sh",
            "cargo test",
            "bash check.sh && rm x",
        ] {
            assert_eq!(script_of(command), None, "{command}");
        }
    }

    #[test]
    fn a_script_run_among_other_programs_is_one_still() {
        for command in [
            "bash check.sh",
            "cd x && ./check.sh",
            "true; bash 'check.sh'",
            "(sh run.sh)",
            "ls | python3 x.py",
        ] {
            assert!(runs_script(command), "{command}");
        }
        for command in ["cargo test", "cat check.sh", "bash -c 'ls'", "ls ./x"] {
            assert!(!runs_script(command), "{command}");
        }
    }

    #[test]
    fn a_runner_is_known_by_name_or_path() {
        for word in [
            "bash",
            "/bin/sh",
            "python3.12",
            "/usr/bin/python",
            "env",
            "xargs",
        ] {
            assert!(is_runner(word), "{word}");
        }
        for word in ["cargo", "ls", "/opt/tools/lint", "pythonic"] {
            assert!(!is_runner(word), "{word}");
        }
    }
}
