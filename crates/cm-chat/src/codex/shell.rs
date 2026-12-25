//! The words of a command as the official server writes them, down to what the model asked for.

use std::str::Chars;

const SHELLS: [&str; 3] = ["bash", "sh", "zsh"];

/// `command` without the shell it is run by: `ls` of `/bin/bash -lc 'ls'`. Anything else as it is.
pub(crate) fn plain(command: &str) -> String {
    script_of(command).unwrap_or_else(|| command.to_owned())
}

fn script_of(command: &str) -> Option<String> {
    let [shell, flag, script] = <[String; 3]>::try_from(words_of(command)?).ok()?;
    let is_shell = shell
        .rsplit('/')
        .next()
        .is_some_and(|name| SHELLS.contains(&name));
    (is_shell && matches!(flag.as_str(), "-lc" | "-c") && !script.trim().is_empty())
        .then_some(script)
}

/// The words a shell would make of `command`; none where that takes more than undoing quotes, so
/// that nothing which also runs is ever left out.
fn words_of(command: &str) -> Option<Vec<String>> {
    let mut words = Vec::new();
    let mut word: Option<String> = None;
    let mut chars = command.chars();
    while let Some(c) = chars.next() {
        match c {
            ' ' | '\t' => words.extend(word.take()),
            '\'' => word
                .get_or_insert_default()
                .push_str(&single_quoted(&mut chars)?),
            '"' => word
                .get_or_insert_default()
                .push_str(&double_quoted(&mut chars)?),
            '\\' => match chars.next()? {
                '\n' => {}
                c => word.get_or_insert_default().push(c),
            },
            '\n' | '|' | '&' | ';' | '<' | '>' | '(' | ')' | '$' | '`' => return None,
            c => word.get_or_insert_default().push(c),
        }
    }
    words.extend(word);
    Some(words)
}

/// What stands before the closing `'`: nothing escapes there.
fn single_quoted(chars: &mut Chars<'_>) -> Option<String> {
    let mut text = String::new();
    loop {
        match chars.next()? {
            '\'' => return Some(text),
            c => text.push(c),
        }
    }
}

/// What stands before the closing `"`, where a backslash escapes only a few characters.
fn double_quoted(chars: &mut Chars<'_>) -> Option<String> {
    let mut text = String::new();
    loop {
        match chars.next()? {
            '"' => return Some(text),
            '$' | '`' => return None,
            '\\' => match chars.next()? {
                '\n' => {}
                c @ ('$' | '`' | '"' | '\\') => text.push(c),
                c => text.extend(['\\', c]),
            },
            c => text.push(c),
        }
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    #[test]
    fn takes_the_shell_off_a_command() {
        for (command, asked) in [
            ("/bin/bash -lc ls", "ls"),
            ("/bin/bash -lc 'git status --short'", "git status --short"),
            ("bash -lc \"echo hi\"", "echo hi"),
            ("/usr/bin/zsh -c 'echo hi there'", "echo hi there"),
            ("/bin/sh  -c\tls ", "ls"),
        ] {
            assert_eq!(plain(command), asked, "{command}");
        }
    }

    #[test]
    fn undoes_the_quotes_the_server_put_around_it() {
        for (command, asked) in [
            (r"/bin/bash -lc 'echo it'\''s'", "echo it's"),
            (r#"/bin/bash -lc "echo it's""#, "echo it's"),
            (
                r#"/bin/bash -lc "echo 'a' \"b\" "'$HOME'"#,
                r#"echo 'a' "b" $HOME"#,
            ),
            (
                r#"/bin/bash -lc "echo \"it's\" '\"q\"' "'`date` '"\\\\""#,
                r#"echo "it's" '"q"' `date` \\"#,
            ),
            (r#"/bin/bash -lc "printf 'a\nb'""#, r"printf 'a\nb'"),
            (r"/bin/bash -lc echo\ hi", "echo hi"),
        ] {
            assert_eq!(plain(command), asked, "{command}");
        }
    }

    #[test]
    fn keeps_every_line_of_a_script() {
        let script = "for i in 1 2 3; do\n  echo line $i\ndone | tail -1";
        assert_eq!(plain(&format!("/bin/bash -lc '{script}'")), script);
        assert_eq!(
            plain("/bin/bash -lc \\\n'echo 名字 \"é\"'"),
            "echo 名字 \"é\""
        );
    }

    #[test]
    fn leaves_anything_else_as_it_is() {
        for command in [
            "",
            " ",
            "ls -la",
            "/bin/bash",
            "/bin/bash -lc",
            "/bin/bash -lc ''",
            "/bin/bash script.sh now",
            "/bin/bash -x ls",
            "python3 -c 'print(1)'",
            "/opt/notbash -lc ls",
            "write_stdin --session-id 91524 'yes\n'",
        ] {
            assert_eq!(plain(command), command);
        }
    }

    #[test]
    fn never_hides_what_runs_beside_the_script() {
        for command in [
            "/bin/bash -lc ls -la",
            "/bin/bash -lc 'ls' && rm notes.txt",
            "/bin/bash -lc ls;id",
            "/bin/bash -lc 'ls'\nid",
            "/bin/bash -lc ls >notes.txt",
            "/bin/bash -lc \"echo $HOME\"",
            "/bin/bash -lc `id`",
        ] {
            assert_eq!(plain(command), command);
        }
    }

    #[test]
    fn leaves_a_command_whose_quotes_stay_open() {
        for command in [
            "/bin/bash -lc 'ls",
            "/bin/bash -lc \"ls",
            "/bin/bash -lc \"ls\\",
            "/bin/bash -lc ls\\",
            "'",
        ] {
            assert_eq!(plain(command), command);
        }
    }
}
