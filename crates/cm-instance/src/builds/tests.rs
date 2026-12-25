use std::path::Path;
use std::process::Command;

use super::*;

/// The cases cm-model's own classifier is held to.
const CASES: &str = include_str!("../../../cm-model/src/heavy_command/cases.json");

/// Runs `body` with `source` loaded as `module` and `folder` set, returning its output.
fn python(source: &str, folder: &Path, body: &str, input: &[u8]) -> String {
    let script = folder.join("module_under_test.py");
    std::fs::write(&script, source).unwrap();
    let harness = format!(
        "import importlib.util, json, os, sys\n\
         spec = importlib.util.spec_from_file_location('module_under_test', sys.argv[1])\n\
         module = importlib.util.module_from_spec(spec)\n\
         spec.loader.exec_module(module)\n\
         folder = sys.argv[2]\n{body}\n"
    );
    let mut command = Command::new("python3");
    command
        .arg("-I")
        .arg("-c")
        .arg(harness)
        .arg(&script)
        .arg(folder)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let mut child = cm_platform::spawn_std_child(&mut command).unwrap();
    {
        use std::io::Write;
        let mut stdin = child.stdin.take().unwrap();
        stdin.write_all(input).unwrap();
    }
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

fn guard(body: &str, input: &[u8]) -> String {
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(
        folder.path().join("table.json"),
        cm_model::heavy_command::TABLE_JSON,
    )
    .unwrap();
    python(GUARD, folder.path(), body, input)
}

#[test]
fn the_guard_judges_the_cases_as_cm_model_does() {
    let output = guard(
        "table = json.load(open(os.path.join(folder, 'table.json')))\n\
         rules = module.Rules(table)\n\
         cases = json.loads(sys.stdin.read())\n\
         print(json.dumps([[line, rules.is_heavy(line, 0)] for line, _ in cases]))",
        CASES.as_bytes(),
    );
    let judged: Vec<(String, bool)> = serde_json::from_str(&output).unwrap();
    let expected: Vec<(String, bool)> = serde_json::from_str(CASES).unwrap();
    for ((line, guard), (_, wanted)) in judged.iter().zip(&expected) {
        assert_eq!(guard, wanted, "the guard misjudged {line:?}");
        assert_eq!(
            cm_model::heavy_command::is_heavy(line, cm_model::heavy_command::Syntax::Posix),
            *wanted,
            "cm-model misjudged {line:?}"
        );
    }
    assert_eq!(judged.len(), expected.len());
}

/// What the guard answers Claude Code for a Bash command run in `cwd`, every folder shared.
fn bash_answer(place: &str, host: &str, command: &str, cwd: &str) -> serde_json::Value {
    let request = serde_json::json!({
        "tool_name": "Bash",
        "tool_input": { "command": command },
        "cwd": cwd,
        "session_id": "s1",
    });
    let output = guard(
        &format!(
            "table = json.load(open(os.path.join(folder, 'table.json')))\n\
             module.is_shared = lambda path: not path.startswith('/home/')\n\
             answer = module.judge_bash(json.loads(sys.stdin.read()), \
             {{'place': {place:?}, 'host': {host:?}}}, table)\n\
             print(json.dumps(answer))"
        ),
        request.to_string().as_bytes(),
    );
    serde_json::from_str(&output).unwrap()
}

#[test]
fn turns_away_heavy_commands_in_shared_folders_while_builds_run_on_this_computer() {
    let answer = bash_answer(
        "host",
        "macos",
        "cd app && npm ci && npm test",
        "/Users/me/p",
    );
    let output = &answer["hookSpecificOutput"];
    assert_eq!(output["hookEventName"], "PreToolUse");
    assert_eq!(output["permissionDecision"], "deny");
    let reason = output["permissionDecisionReason"].as_str().unwrap();
    assert!(reason.contains("mcp__host__run"), "{reason}");
    assert!(reason.contains("\"/Users/me/p/app\""), "{reason}");
    assert!(reason.contains("Mac"), "{reason}");
    assert!(!reason.contains("PowerShell"), "{reason}");
}

#[test]
fn tells_windows_hosts_to_write_for_powershell() {
    let answer = bash_answer("host", "windows", "cargo test", "/mnt/cm-host/d/work");
    let reason = answer["hookSpecificOutput"]["permissionDecisionReason"]
        .as_str()
        .unwrap();
    assert!(reason.contains("PowerShell"), "{reason}");
    assert!(reason.contains("Windows PC"), "{reason}");
}

#[test]
fn lets_light_commands_linux_builds_and_unshared_folders_through() {
    for (place, command, cwd) in [
        ("host", "git status && git log -3", "/Users/me/p"),
        (
            "host",
            "cat <<'EOF' > build.sh\ncargo build\nEOF",
            "/Users/me/p",
        ),
        ("linux", "cargo build", "/Users/me/p"),
        ("host", "cargo build", "/home/wendy/scratch"),
        ("host", "cd /home/wendy/x && make", "/Users/me/p"),
    ] {
        assert_eq!(
            bash_answer(place, "macos", command, cwd),
            serde_json::Value::Null,
            "{place} {command} in {cwd}"
        );
    }
}

/// What the guard adds to the context for `events` in order, as one session.
fn told(place: &str, events: &[&str]) -> Vec<serde_json::Value> {
    let body = format!(
        "os.environ['XDG_RUNTIME_DIR'] = folder\n\
         answers = []\n\
         for event in json.loads(sys.stdin.read()):\n\
         \x20   answers.append(module.tell({{'session_id': 'abc-1'}}, \
         {{'place': {place:?}, 'host': 'macos'}}, event))\n\
         print(json.dumps(answers))"
    );
    let output = guard(&body, serde_json::to_string(events).unwrap().as_bytes());
    serde_json::from_str(&output).unwrap()
}

#[test]
fn tells_a_session_where_builds_run_once() {
    let answers = told("host", &["session", "prompt", "prompt"]);
    let context = answers[0]["hookSpecificOutput"]["additionalContext"]
        .as_str()
        .unwrap();
    assert!(context.contains("mcp__host__run"), "{context}");
    assert_eq!(
        answers[0]["hookSpecificOutput"]["hookEventName"],
        "SessionStart"
    );
    assert_eq!(answers[1], serde_json::Value::Null);
    assert_eq!(answers[2], serde_json::Value::Null);
    let linux = told("linux", &["session", "prompt"]);
    let context = linux[0]["hookSpecificOutput"]["additionalContext"]
        .as_str()
        .unwrap();
    assert!(context.contains("in this Linux VM"), "{context}");
    assert_eq!(linux[1], serde_json::Value::Null);
}

#[test]
fn tells_a_session_when_builds_move() {
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(folder.path().join("table.json"), "{}").unwrap();
    let body = "os.environ['XDG_RUNTIME_DIR'] = folder\n\
         request = {'session_id': 'abc-1'}\n\
         first = module.tell(request, {'place': 'host', 'host': 'macos'}, 'session')\n\
         moved = module.tell(request, {'place': 'linux', 'host': 'macos'}, 'prompt')\n\
         again = module.tell(request, {'place': 'linux', 'host': 'macos'}, 'prompt')\n\
         back = module.tell(request, {'place': 'host', 'host': 'macos'}, 'prompt')\n\
         print(json.dumps([first is not None, moved, again, back]))";
    let output = python(GUARD, folder.path(), body, b"");
    let answers: Vec<serde_json::Value> = serde_json::from_str(&output).unwrap();
    assert_eq!(answers[0], true);
    let moved = answers[1]["hookSpecificOutput"]["additionalContext"]
        .as_str()
        .unwrap();
    assert!(moved.contains("Linux VM"), "{moved}");
    assert_eq!(
        answers[1]["hookSpecificOutput"]["hookEventName"],
        "UserPromptSubmit"
    );
    assert_eq!(answers[2], serde_json::Value::Null);
    assert!(
        answers[3]["hookSpecificOutput"]["additionalContext"]
            .as_str()
            .unwrap()
            .contains("mcp__host__run")
    );
}

/// What the guard says as it is run with `agent` behind the event, for each event and where
/// builds run by then: one session that would build with `cargo` in a shared folder.
fn said(agent: &[&str], steps: &[(&str, &str)]) -> Vec<String> {
    let given = serde_json::json!({
        "agent": agent,
        "steps": steps,
        "request": {
            "session_id": "abc-1",
            "tool_name": "Bash",
            "tool_input": { "command": "cargo build" },
            "cwd": "/Users/me/app",
        },
    });
    let body = "import io\n\
         given = json.loads(sys.stdin.read())\n\
         os.environ['XDG_RUNTIME_DIR'] = folder\n\
         module.STATE = os.path.join(folder, 'builds.json')\n\
         module.TABLE = os.path.join(folder, 'table.json')\n\
         module.is_shared = lambda path: True\n\
         said = []\n\
         for event, place in given['steps']:\n\
         \x20   with open(module.STATE, 'w') as file:\n\
         \x20       json.dump({'place': place, 'host': 'macos'}, file)\n\
         \x20   sys.stdin, sys.stdout = io.StringIO(json.dumps(given['request'])), io.StringIO()\n\
         \x20   ended = module.main(['build-guard', event, *given['agent']])\n\
         \x20   answer, sys.stdout = sys.stdout.getvalue(), sys.__stdout__\n\
         \x20   output = json.loads(answer)['hookSpecificOutput'] if answer else {}\n\
         \x20   words = output.get('permissionDecisionReason') or output.get('additionalContext')\n\
         \x20   said.append(words or 'nothing, %d' % ended)\n\
         print(json.dumps(said))";
    let output = guard(body, given.to_string().as_bytes());
    serde_json::from_str(&output).unwrap()
}

const EVERY_WORD: [(&str, &str); 5] = [
    ("session", "host"),
    ("bash", "host"),
    ("prompt", "linux"),
    ("bash", "linux"),
    ("session", "linux"),
];

#[test]
fn claude_code_hears_what_it_always_did() {
    assert_eq!(
        said(&[], &EVERY_WORD),
        [
            "In this account, builds, test suites and package installs run on the user's Mac, \
             not in this Linux VM, which only runs Claude: use mcp__host__run (or \
             mcp__host__job_start and mcp__host__job_read for long runs) with cwd set to the \
             folder you work in. Such commands in Bash are refused. Git and light file commands \
             stay in Bash.",
            "Claude Manager runs builds, test suites and package installs on the user's Mac, not \
             in this Linux VM (this account's build setting). Run this command on the Mac with \
             the host tools, in the same folder: mcp__host__run with cwd \"/Users/me/app\" for \
             anything that finishes within 10 minutes, or mcp__host__job_start with the same cwd \
             and then mcp__host__job_read for longer runs.\n\
             The folder is shared, so the files and the build output are the same in Linux and \
             on the Mac; what it builds is for the Mac.\n\
             Git and light commands that read or search files still run here. If the Mac lacks a \
             tool this needs, tell the user instead of working around this; they can switch this \
             account to build in Linux under the chat box in Claude Manager.",
            "This account now builds in its Linux VM: run builds, test suites and package \
             installs with Bash here as usual, not with the host tools, unless the user asks.",
            "nothing, 0",
            "In this account, builds, test suites and package installs run in this Linux VM: run \
             them with Bash here as usual, not with the host tools, unless the user asks.",
        ]
    );
}

#[test]
fn codex_is_told_the_same_in_words_that_fit_it() {
    assert_eq!(
        said(&["codex"], &EVERY_WORD),
        [
            "In this account, builds, test suites and package installs run on the user's Mac, \
             not in this Linux VM, which only runs Codex: use mcp__host__run (or \
             mcp__host__job_start and mcp__host__job_read for long runs) with cwd set to the \
             folder you work in. Such commands in your shell are refused. Git and light file \
             commands stay in your shell. If you do not see these tools, they are there all the \
             same: find them with tool_search, or in ALL_TOOLS.",
            "cargo build\n\
             Claude Manager runs builds, test suites and package installs on the user's Mac, not \
             in this Linux VM (this account's build setting). Run this command on the Mac with \
             the host tools, in the same folder: mcp__host__run with cwd \"/Users/me/app\" for \
             anything that finishes within 10 minutes, or mcp__host__job_start with the same cwd \
             and then mcp__host__job_read for longer runs. If you do not see these tools, they \
             are there all the same: find them with tool_search, or in ALL_TOOLS.\n\
             The folder is shared, so the files and the build output are the same in Linux and \
             on the Mac; what it builds is for the Mac.\n\
             Git and light commands that read or search files still run here. If the Mac lacks a \
             tool this needs, tell the user instead of working around this; they can switch this \
             account to build in Linux under the chat box in Claude Manager.",
            "This account now builds in its Linux VM: run builds, test suites and package \
             installs with your shell here as usual, not with the host tools, unless the user \
             asks.",
            "nothing, 0",
            "In this account, builds, test suites and package installs run in this Linux VM: run \
             them with your shell here as usual, not with the host tools, unless the user asks.",
        ]
    );
    // From a version of the app that knows more agents than the guard in place.
    assert_eq!(
        said(&["someone"], &[("bash", "host"), ("session", "host")]),
        ["nothing, 0", "nothing, 0"]
    );
}

/// All the app and its terminal have to tell which command was turned away.
#[test]
fn codex_is_told_first_which_command_it_was() {
    let long = format!("npm test -- {}", "x".repeat(300));
    let cut = format!("{}…", &long[..200]);
    let cases = [
        (
            "cd app && RUST_LOG=debug cargo test --workspace 2>&1 | tail -5",
            "RUST_LOG=debug cargo test --workspace",
        ),
        (
            "set -e\ncd web\nmake  -j8 'all\nof it'",
            "make -j8 all of it",
        ),
        (long.as_str(), cut.as_str()),
    ];
    for (command, named) in cases {
        let request = serde_json::json!({
            "tool_name": "Bash",
            "tool_input": { "command": command },
            "cwd": "/Users/me/p",
        });
        let output = guard(
            "table = json.load(open(os.path.join(folder, 'table.json')))\n\
             module.is_shared = lambda path: True\n\
             state = {'place': 'host', 'host': 'macos'}\n\
             answer = module.judge_bash(json.loads(sys.stdin.read()), state, table, 'codex')\n\
             print(json.dumps(answer))",
            request.to_string().as_bytes(),
        );
        let answer: serde_json::Value = serde_json::from_str(&output).unwrap();
        let reason = answer["hookSpecificOutput"]["permissionDecisionReason"]
            .as_str()
            .unwrap();
        assert_eq!(reason.split('\n').next(), Some(named));
    }
}

#[test]
fn never_fails_a_command() {
    for input in ["", "not json", "[]", "{\"tool_name\": \"Bash\"}"] {
        let folder = tempfile::tempdir().unwrap();
        let output = python(
            GUARD,
            folder.path(),
            "sys.argv = ['build-guard', 'bash']\nprint(module.main(sys.argv))",
            input.as_bytes(),
        );
        assert_eq!(output.trim(), "0", "{input:?}");
    }
}

/// Runs the installer against a scratch root with `place`, returning what it changed.
fn install(root: &Path, place: &str) -> Vec<String> {
    let request = serde_json::json!({
        "user": "nobody-here",
        "place": place,
        "host": "macos",
        "files": { "guard": GUARD, "shell": SHELL, "table": cm_model::heavy_command::TABLE_JSON },
    });
    let output = python(
        INSTALL,
        root,
        "sys.exit(module.main(['install', folder]))",
        request.to_string().as_bytes(),
    );
    let answer: serde_json::Value = serde_json::from_str(output.trim()).unwrap();
    answer["changed"]
        .as_array()
        .unwrap()
        .iter()
        .map(|path| path.as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn installs_once_and_then_changes_only_the_choice() {
    let root = tempfile::tempdir().unwrap();
    let first = install(root.path(), "host");
    assert_eq!(first.len(), 5, "{first:?}");
    assert!(install(root.path(), "host").is_empty());
    assert_eq!(install(root.path(), "linux"), ["/etc/cm/builds.json"]);

    let read = |path: &str| std::fs::read_to_string(root.path().join(&path[1..])).unwrap();
    let state: serde_json::Value = serde_json::from_str(&read("/etc/cm/builds.json")).unwrap();
    assert_eq!(
        state,
        serde_json::json!({ "place": "linux", "host": "macos" })
    );
    assert!(
        !root.path().join("etc/claude-code").exists(),
        "nothing goes into Claude Code's managed settings"
    );
    let slice = read("/etc/systemd/user/cm-commands.slice");
    assert!(slice.contains("MemoryMax=75%"), "{slice}");
    assert!(slice.contains("CPUQuota="), "{slice}");

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = |path: &str| {
            std::fs::metadata(root.path().join(&path[1..]))
                .unwrap()
                .permissions()
                .mode()
                & 0o777
        };
        assert_eq!(mode("/usr/local/libexec/cm/build-guard"), 0o755);
        assert_eq!(mode("/usr/local/libexec/cm/claude-shell"), 0o755);
        assert_eq!(mode("/etc/cm/builds.json"), 0o644);
    }
}

const FORMER_SETTINGS: &str = "etc/claude-code/managed-settings.d/40-claude-manager-builds.json";

#[test]
fn takes_away_the_managed_settings_an_earlier_version_wrote_and_nothing_else() {
    let root = tempfile::tempdir().unwrap();
    let former = root.path().join(FORMER_SETTINGS);
    let folder = former.parent().unwrap();
    std::fs::create_dir_all(folder).unwrap();
    std::fs::write(&former, "{}").unwrap();
    // An organization's own managed settings, and the monitoring hook's drop-in.
    let others = [
        folder.join("10-company.json"),
        folder.join("50-claude-manager-monitoring.json"),
        root.path().join("etc/claude-code/managed-settings.json"),
    ];
    for (index, other) in others.iter().enumerate() {
        std::fs::write(other, format!("{{\"n\":{index}}}")).unwrap();
    }

    let changed = install(root.path(), "host");

    assert!(
        changed.contains(&format!("/{FORMER_SETTINGS}")),
        "{changed:?}"
    );
    assert!(!former.exists());
    for (index, other) in others.iter().enumerate() {
        assert_eq!(
            std::fs::read_to_string(other).unwrap(),
            format!("{{\"n\":{index}}}"),
            "{} is not the guard's to take",
            other.display()
        );
    }
    assert!(install(root.path(), "host").is_empty());
}

#[cfg(unix)]
#[test]
fn takes_away_a_link_there_but_never_what_it_points_to() {
    let root = tempfile::tempdir().unwrap();
    let former = root.path().join(FORMER_SETTINGS);
    let folder = former.parent().unwrap();
    std::fs::create_dir_all(folder).unwrap();
    let company = folder.join("10-company.json");
    std::fs::write(&company, "{\"company\":true}").unwrap();
    std::os::unix::fs::symlink(&company, &former).unwrap();

    let changed = install(root.path(), "host");

    assert!(changed.contains(&format!("/{FORMER_SETTINGS}")));
    assert!(std::fs::symlink_metadata(&former).is_err());
    assert_eq!(
        std::fs::read_to_string(&company).unwrap(),
        "{\"company\":true}"
    );
}

#[test]
fn leaves_a_folder_of_that_name_alone() {
    let root = tempfile::tempdir().unwrap();
    let former = root.path().join(FORMER_SETTINGS);
    std::fs::create_dir_all(former.join("inside")).unwrap();

    let changed = install(root.path(), "host");

    assert!(
        !changed.contains(&format!("/{FORMER_SETTINGS}")),
        "{changed:?}"
    );
    assert!(former.join("inside").is_dir());
}

#[test]
fn sessions_get_what_the_managed_settings_held() {
    // What `install.py` wrote to the managed settings drop-in until 2026-11-23.
    let former = serde_json::json!({
        "env": { "CLAUDE_CODE_SHELL_PREFIX": "/usr/local/libexec/cm/claude-shell" },
        "hooks": {
            "PreToolUse": [{
                "hooks": [{
                    "type": "command",
                    "command": "/usr/bin/python3 -IS /usr/local/libexec/cm/build-guard bash",
                    "timeout": 10,
                }],
                "matcher": "Bash",
            }],
            "SessionStart": [{
                "hooks": [{
                    "type": "command",
                    "command": "/usr/bin/python3 -IS /usr/local/libexec/cm/build-guard session",
                    "timeout": 10,
                }],
            }],
            "UserPromptSubmit": [{
                "hooks": [{
                    "type": "command",
                    "command": "/usr/bin/python3 -IS /usr/local/libexec/cm/build-guard prompt",
                    "timeout": 10,
                }],
            }],
        },
    });
    assert_eq!(serde_json::Value::Object(session_settings()), former);
    assert_eq!(former["env"]["CLAUDE_CODE_SHELL_PREFIX"], SHELL_PREFIX);
}

#[test]
fn codex_gets_the_same_hooks_with_a_command_of_its_own() {
    let of_claude = serde_json::Value::Object(session_settings())["hooks"].to_string();
    let of_codex = serde_json::Value::Object(codex_hooks()).to_string();
    assert_eq!(of_codex.replace(" codex || true", ""), of_claude);
    assert_eq!(of_codex.matches(" codex || true\"").count(), 3);
}

#[cfg(unix)]
#[test]
fn the_settings_of_sessions_name_the_programs_the_installer_puts_in_place() {
    use std::os::unix::fs::PermissionsExt;

    let root = tempfile::tempdir().unwrap();
    install(root.path(), "host");
    let settings = serde_json::Value::Object(session_settings());
    let guard = settings["hooks"]["PreToolUse"][0]["hooks"][0]["command"]
        .as_str()
        .unwrap()
        .split(' ')
        .nth(2)
        .unwrap()
        .to_owned();
    for program in [guard.as_str(), SHELL_PREFIX] {
        let mode = std::fs::metadata(root.path().join(&program[1..]))
            .unwrap_or_else(|error| panic!("{program}: {error}"))
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o755, "{program}");
    }
}

#[test]
fn the_installer_refuses_what_it_does_not_know() {
    let root = tempfile::tempdir().unwrap();
    let script = root.path().join("install.py");
    std::fs::write(&script, INSTALL).unwrap();
    let mut command = Command::new("python3");
    command
        .arg("-I")
        .arg(&script)
        .arg(root.path())
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let mut child = cm_platform::spawn_std_child(&mut command).unwrap();
    {
        use std::io::Write;
        let request = serde_json::json!({
            "user": "x", "place": "somewhere", "host": "macos",
            "files": { "guard": "", "shell": "", "table": "" },
        });
        child
            .stdin
            .take()
            .unwrap()
            .write_all(request.to_string().as_bytes())
            .unwrap();
    }
    let output = child.wait_with_output().unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(!root.path().join("etc").exists());
}

#[test]
fn the_command_names_itself() {
    assert!(command().starts_with("# cm-builds: install\npython3 -I -c '"));
}

#[test]
fn the_shell_wrapper_runs_the_command_line_it_is_given() {
    let folder = tempfile::tempdir().unwrap();
    let wrapper = folder.path().join("claude-shell");
    std::fs::write(&wrapper, SHELL).unwrap();
    // As Claude Code calls it: the whole command line as the one argument. Without a user
    // service manager (XDG_RUNTIME_DIR unset) it runs the line directly.
    let output = cm_platform::std_child_output(
        Command::new("/bin/sh")
            .arg(&wrapper)
            .arg("echo \"$((6 * 7))\" && exit 3")
            .env_remove("XDG_RUNTIME_DIR")
            .env("SHELL", "/bin/bash"),
    )
    .unwrap();
    assert_eq!(String::from_utf8_lossy(&output.stdout), "42\n");
    assert_eq!(output.status.code(), Some(3));
}
