use super::*;

fn refused(result: Result<String, ApiError>) -> String {
    result
        .unwrap_err()
        .param("reason")
        .unwrap_or_default()
        .to_owned()
}

#[test]
fn a_rule_is_its_kind_then_its_value() {
    assert_eq!(
        parse("prefix: cargo test ").unwrap(),
        (CrewRuleKind::Prefix, "cargo test")
    );
    assert_eq!(
        parse("read:/data/logs").unwrap(),
        (CrewRuleKind::Read, "/data/logs")
    );
    assert!(parse("cargo test").is_err());
    assert!(parse("always:ls").is_err());
    for kind in [
        CrewRuleKind::Exact,
        CrewRuleKind::Prefix,
        CrewRuleKind::Read,
        CrewRuleKind::Tool,
    ] {
        assert_eq!(kind_of(word(kind)), Some(kind));
    }
}

/// SRPTGR5E: a prefix lets through only plain words after a start that cannot run anything.
#[test]
fn a_prefix_is_plain_words_that_run_no_shell() {
    assert_eq!(
        checked_command(CrewRuleKind::Prefix, "cargo test").unwrap(),
        "cargo test"
    );
    for (prefix, reason) in [
        ("cargo test; rm", "shell"),
        ("echo $HOME", "shell"),
        ("git log 'x'", "shell"),
        ("bash", "runner"),
        ("/usr/bin/env cargo", "runner"),
        ("python3.12 -m", "runner"),
        ("xargs rm", "runner"),
        ("./scripts/check.sh", "script"),
        ("bash scripts/check.sh", "script"),
    ] {
        assert_eq!(
            refused(checked_command(CrewRuleKind::Prefix, prefix)),
            reason,
            "{prefix}"
        );
    }
    assert_eq!(
        checked_command(CrewRuleKind::Exact, "cargo test && cargo fmt").unwrap(),
        "cargo test && cargo fmt"
    );
    assert_eq!(
        refused(checked_command(CrewRuleKind::Exact, "sh run.sh")),
        "script"
    );
}

/// SRPTGR5E.
#[test]
fn a_rule_covers_its_command_and_nothing_more() {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    let context = Context { base: &base };
    let covered = |kind, value: &str, command: &str| covers(kind, value, command, &context);
    assert!(covered(CrewRuleKind::Exact, "cargo test", " cargo test "));
    assert!(!covered(
        CrewRuleKind::Exact,
        "cargo test",
        "cargo test --all"
    ));
    assert!(covered(CrewRuleKind::Prefix, "cargo test", "cargo test"));
    assert!(covered(
        CrewRuleKind::Prefix,
        "cargo test",
        "cargo test -p cm-store \"some name\""
    ));
    for command in [
        "cargo testing",
        "cargo test; rm -rf /",
        "cargo test && rm x",
        "cargo test | sh",
        "cargo test $(rm x)",
        "cargo test `rm x`",
        "cargo test > out",
        "cargo test\nrm x",
        "cargo fmt",
    ] {
        assert!(
            !covered(CrewRuleKind::Prefix, "cargo test", command),
            "{command}"
        );
    }
    // A script is approved by what it holds, never by a rule.
    assert!(!covered(CrewRuleKind::Exact, "./check.sh", "./check.sh"));
}

/// SRPTGR5E: a program is named by its whole path; one that runs others, or that members can
/// change, is not a rule.
#[cfg(unix)]
#[test]
fn a_tool_is_a_program_by_its_whole_path() {
    let dir = tempfile::tempdir().unwrap();
    let top = dir.path().canonicalize().unwrap();
    let tools = top.join("tools");
    let own = top.join("repo");
    std::fs::create_dir_all(&tools).unwrap();
    std::fs::create_dir_all(own.join("bin")).unwrap();
    std::fs::write(tools.join("lint"), "#!/bin/sh\n").unwrap();
    std::fs::write(own.join("bin/lint"), "#!/bin/sh\n").unwrap();
    std::os::unix::fs::symlink(tools.join("lint"), tools.join("alias")).unwrap();
    std::os::unix::fs::symlink("/bin/sh", tools.join("shell")).unwrap();
    let lint = tools.join("lint").display().to_string();
    let owned = [own.clone()];
    assert_eq!(checked_tool(&lint, &owned).unwrap(), lint);
    assert_eq!(
        checked_tool(&tools.join("alias").display().to_string(), &owned).unwrap(),
        lint
    );
    for (value, reason) in [
        ("tools/lint".to_owned(), "relative"),
        (format!("{}/../tools/lint", tools.display()), "relative"),
        (tools.join("missing").display().to_string(), "missing"),
        (tools.display().to_string(), "missing"),
        (tools.join("shell").display().to_string(), "runner"),
        (own.join("bin/lint").display().to_string(), "inside"),
    ] {
        assert_eq!(refused(checked_tool(&value, &owned)), reason, "{value}");
    }

    let context = Context { base: &own };
    let covered = |command: &str| covers(CrewRuleKind::Tool, &lint, command, &context);
    assert!(covered(&format!("{lint} --check src")));
    assert!(covered(&format!(
        "{} --check",
        tools.join("alias").display()
    )));
    for command in [
        "lint --check".to_owned(),
        "../tools/lint".to_owned(),
        format!("{lint} --check; rm x"),
        format!("{lint} $(id)"),
        format!("{} x", own.join("bin/lint").display()),
    ] {
        assert!(!covered(&command), "{command}");
    }
}
