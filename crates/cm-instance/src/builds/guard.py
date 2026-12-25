"""Claude Manager's build guard (docs/host-builds.md).

The account's agents run it before each command (`bash`), when a session starts (`session`) and
when the user sends a prompt (`prompt`), and say which agent it is after that: Codex does, and
Claude Code's sessions say nothing. While the account builds on this computer, a command
that compiles, runs a test suite or installs packages in a shared folder is turned away with
how to run it through the host tools instead; the session is told where builds run, and told
again when that changes. It never fails a command: anything unexpected lets it through.

The rules are cm-model's heavy-command table; `judge` reads them the way cm-model does.
"""

import json
import os
import re
import sys

STATE = "/etc/cm/builds.json"
TABLE = "/usr/local/libexec/cm/heavy-commands.json"
MAX_INPUT = 1024 * 1024
MAX_DEPTH = 4
SHARED_TYPES = ("virtiofs", "fuse.sshfs")
SHARE_ROOT = "/mnt/cm"
HOSTS = {"macos": "Mac", "windows": "Windows PC"}
#: How each agent is spoken to: its name, what it runs commands with, where the host tools are
#: when it does not see them, and whether a refusal names the command first. Codex tells the
#: person nothing of a command that was turned away but the reason.
AGENTS = {
    "claude": {"name": "Claude", "shell": "Bash", "where": "", "names_command": False},
    "codex": {
        "name": "Codex",
        "shell": "your shell",
        "where": " If you do not see these tools, they are there all the same: find them with "
        "tool_search, or in ALL_TOOLS.",
        "names_command": True,
    },
}
MAX_NAMED = 200
SESSION_ID = re.compile(r"^[A-Za-z0-9._-]{1,128}$")


def main(argv):
    event = argv[1] if len(argv) > 1 else "bash"
    agent = argv[2] if len(argv) > 2 else "claude"
    try:
        request = json.loads(sys.stdin.read(MAX_INPUT))
        state = read_json(STATE)
        if not isinstance(request, dict) or not isinstance(state, dict):
            return 0
        if event == "bash":
            answer = judge_bash(request, state, read_json(TABLE), agent)
        else:
            answer = tell(request, state, event, agent)
    except Exception:
        return 0
    if answer is not None:
        sys.stdout.write(json.dumps(answer))
    return 0


def read_json(path):
    with open(path, encoding="utf-8") as file:
        return json.load(file)


def judge_bash(request, state, table, agent="claude"):
    if state.get("place") != "host" or request.get("tool_name") != "Bash":
        return None
    tool_input = request.get("tool_input")
    command = tool_input.get("command") if isinstance(tool_input, dict) else None
    cwd = request.get("cwd")
    if not isinstance(command, str) or not isinstance(cwd, str) or not cwd.startswith("/"):
        return None
    found = heavy_command(Rules(table), command, cwd)
    if found is None or not is_shared(found[1]):
        return None
    return {
        "hookSpecificOutput": {
            "hookEventName": "PreToolUse",
            "permissionDecision": "deny",
            "permissionDecisionReason": refusal(state, *found, agent),
        }
    }


def heavy_command(rules, line, cwd):
    """The words of the first heavy command of `line` and the folder it runs in, following `cd`;
    None if none."""
    commands = split_commands(line, True)
    if commands is None:
        return None
    folder = cwd
    for words in commands:
        if words[0] in ("cd", "pushd"):
            target = next((word for word in words[1:] if not word.startswith("-")), None)
            if target is None or target == "-":
                continue
            target = os.path.expanduser(target)
            folder = os.path.normpath(os.path.join(folder, target))
        elif rules.is_heavy_command(words, 0):
            return words, folder
    return None


def is_shared(folder):
    """Whether `folder` is in a folder shared from this computer (same files on both)."""
    path = os.path.realpath(folder)
    best = None
    with open("/proc/self/mountinfo", encoding="utf-8", errors="replace") as file:
        for line in file:
            fields = line.split()
            if "-" not in fields:
                continue
            separator = fields.index("-")
            if len(fields) <= separator + 1 or len(fields) < 5:
                continue
            point = unescape(fields[4])
            inside = path == point or path.startswith(point.rstrip("/") + "/")
            if inside and (best is None or len(point) >= len(best[0])):
                best = (point, fields[separator + 1])
    if best is None:
        return False
    point, kind = best
    if kind not in SHARED_TYPES:
        return False
    return not (point == SHARE_ROOT or point.startswith(SHARE_ROOT + "/") or "/.claude/" in point + "/")


def unescape(text):
    return re.sub(r"\\([0-7]{3})", lambda match: chr(int(match.group(1), 8)), text)


def refusal(state, words, folder, agent):
    host = HOSTS.get(state.get("host"), "computer")
    spoken = AGENTS[agent]
    lines = [
        "Claude Manager runs builds, test suites and package installs on the user's %s, "
        "not in this Linux VM (this account's build setting). Run this command on the %s "
        "with the host tools, in the same folder: mcp__host__run with cwd %s for anything "
        "that finishes within 10 minutes, or mcp__host__job_start with the same cwd and then "
        "mcp__host__job_read for longer runs.%s"
        % (host, host, json.dumps(folder), spoken["where"]),
        "The folder is shared, so the files and the build output are the same in Linux and on "
        "the %s; what it builds is for the %s." % (host, host),
    ]
    if state.get("host") == "windows":
        lines.append(
            "The host shell is PowerShell: write the command for PowerShell (for example `;` "
            "instead of `&&` on Windows PowerShell 5, `$env:NAME = 'value'` instead of "
            "`export`), using the tools installed on Windows."
        )
    lines.append(
        "Git and light commands that read or search files still run here. If the %s lacks "
        "a tool this needs, tell the user instead of working around this; they can switch "
        "this account to build in Linux under the chat box in Claude Manager." % host
    )
    if spoken["names_command"]:
        lines.insert(0, one_line(words))
    return "\n".join(lines)


def one_line(words):
    text = " ".join(" ".join(words).split())
    return text if len(text) <= MAX_NAMED else text[:MAX_NAMED] + "…"


def tell(request, state, event, agent="claude"):
    """What a starting session, or one whose build place changed, needs to know."""
    place = state.get("place")
    if place not in ("host", "linux"):
        return None
    session = request.get("session_id")
    record = told_path(session) if isinstance(session, str) else None
    earlier = None
    if record is not None:
        try:
            with open(record, encoding="utf-8") as file:
                earlier = file.read(16).strip()
        except OSError:
            earlier = None
    if event == "session":
        should_tell = True
    else:
        should_tell = earlier != place and not (earlier is None and place == "linux")
    if record is not None and earlier != place:
        remember(record, place)
    if not should_tell:
        return None
    host = HOSTS.get(state.get("host"), "computer")
    spoken = AGENTS[agent]
    shell = spoken["shell"]
    if place == "host":
        text = (
            "In this account, builds, test suites and package installs run on the user's %s, "
            "not in this Linux VM, which only runs %s: use mcp__host__run (or "
            "mcp__host__job_start and mcp__host__job_read for long runs) with cwd set to the "
            "folder you work in. Such commands in %s are refused. Git and light file "
            "commands stay in %s.%s" % (host, spoken["name"], shell, shell, spoken["where"])
        )
    elif event == "session":
        text = (
            "In this account, builds, test suites and package installs run in this Linux VM: "
            "run them with %s here as usual, not with the host tools, unless the user asks." % shell
        )
    else:
        text = (
            "This account now builds in its Linux VM: run builds, test suites and package "
            "installs with %s here as usual, not with the host tools, unless the user asks." % shell
        )
    hook = "SessionStart" if event == "session" else "UserPromptSubmit"
    return {"hookSpecificOutput": {"hookEventName": hook, "additionalContext": text}}


def told_path(session):
    runtime = os.environ.get("XDG_RUNTIME_DIR")
    if not runtime or not SESSION_ID.match(session):
        return None
    return os.path.join(runtime, "cm-builds", session)


def remember(record, place):
    try:
        os.makedirs(os.path.dirname(record), 0o700, exist_ok=True)
        with open(record, "w", encoding="utf-8") as file:
            file.write(place)
    except OSError:
        pass


# --- Reading command lines, as cm-model's heavy_command/words.rs does. ---


def split_commands(line, posix):
    """The simple commands of `line`, each as its words; None when a quote is never closed."""
    text = without_here_documents(line.replace("\\\n", " ")) if posix else line
    commands, words = [], []
    word = None
    redirect_target = False
    index, length = 0, len(text)

    def end_word():
        nonlocal word, redirect_target
        if word is None:
            return
        if redirect_target:
            redirect_target = False
        else:
            words.append(word)
        word = None

    def end_command():
        nonlocal words, redirect_target
        end_word()
        redirect_target = False
        if words:
            commands.append(words)
            words = []

    while index < length:
        char = text[index]
        index += 1
        if char in " \t\r":
            end_word()
        elif char == "&" and index < length and text[index] == ">":
            pass
        elif char in "\n;&|()":
            end_command()
        elif char in "<>":
            if word is not None and word.isdigit() and word.isascii():
                word = None
            else:
                end_word()
            while index < length and text[index] in "<>&":
                index += 1
            redirect_target = True
        elif char == "#" and word is None:
            while index < length and text[index] != "\n":
                index += 1
        elif char == "'":
            word = word or ""
            end = text.find("'", index)
            if end < 0:
                return None
            word += text[index:end]
            index = end + 1
        elif char == '"':
            word = word or ""
            while True:
                if index >= length:
                    return None
                char = text[index]
                index += 1
                if char == '"':
                    break
                if char == "\\" and posix:
                    if index >= length:
                        return None
                    escaped = text[index]
                    index += 1
                    word += escaped if escaped in '"\\$`' else "\\" + escaped
                else:
                    word += char
        elif char == "\\" and posix:
            if index < length:
                word = (word or "") + text[index]
                index += 1
        else:
            word = (word or "") + char
    end_command()
    return commands


def without_here_documents(line):
    kept = []
    pending = []
    for text in line.split("\n"):
        if pending:
            delimiter, strips_tabs = pending[0]
            candidate = text.lstrip("\t") if strips_tabs else text
            if candidate == delimiter:
                pending.pop(0)
            continue
        pending.extend(here_document_delimiters(text))
        kept.append(text + "\n")
    return "".join(kept)


def here_document_delimiters(text):
    found = []
    rest = text
    while True:
        at = rest.find("<<")
        if at < 0:
            return found
        rest = rest[at + 2 :]
        if rest.startswith("<"):
            rest = rest[1:]
            continue
        strips_tabs = rest.startswith("-")
        if strips_tabs:
            rest = rest[1:]
        trimmed = rest.lstrip(" \t")
        quote = trimmed[:1] if trimmed[:1] in ("'", '"') else None
        unquoted = trimmed[1:] if quote else trimmed
        size = 0
        while size < len(unquoted) and (unquoted[size].isascii() and (unquoted[size].isalnum() or unquoted[size] == "_")):
            size += 1
        if size == 0:
            continue
        delimiter = unquoted[:size]
        after = unquoted[size:]
        if quote and after.startswith(quote):
            after = after[1:]
        rest = after
        found.append((delimiter, strips_tabs))


# --- The rules, as cm-model's heavy_command/mod.rs reads them. ---


class Rules:
    def __init__(self, table):
        self.programs = table["programs"]
        self.aliases = table["aliases"]
        self.wrappers = table["wrappers"]
        self.shells = table["shells"]
        self.keywords = table["keywords"]

    def is_heavy(self, line, depth):
        if depth > MAX_DEPTH:
            return False
        commands = split_commands(line, True)
        return commands is not None and any(self.is_heavy_command(words, depth) for words in commands)

    def is_heavy_command(self, words, depth):
        at = 0
        while at < len(words):
            word = words[at]
            if word == "--" or is_assignment(word) or word in self.keywords:
                at += 1
                continue
            name = program_name(word)
            wrapper = self.wrappers.get(name)
            if wrapper is not None:
                at = after_options(words, at + 1, wrapper.get("values", [])) + wrapper.get("skip", 0)
                continue
            flags = self.shells.get(name)
            if flags is not None:
                rest = words[at + 1 :]
                for position, candidate in enumerate(rest):
                    if candidate in flags:
                        script = rest[position + 1] if position + 1 < len(rest) else None
                        return script is not None and self.is_heavy(script, depth + 1)
                return False
            if name == "eval":
                return self.is_heavy(" ".join(words[at + 1 :]), depth + 1)
            rule = self.rule_of(name)
            return rule is not None and self.is_heavy_rule(rule, words[at + 1 :], depth)
        return False

    def is_heavy_rule(self, rule, arguments, depth):
        if "--help" in arguments or "--version" in arguments:
            return False
        if isinstance(rule, bool):
            return rule
        values = rule.get("values", [])
        if rule.get("command", False):
            at = after_options(arguments, 0, values)
            return self.is_heavy_command(arguments[at:], depth + 1)
        modules = rule.get("modules", {})
        nested = rule.get("nested", {})
        light = rule.get("light")
        at = 0
        while at < len(arguments):
            argument = arguments[at]
            if argument == "-m" and modules:
                module = modules.get(arguments[at + 1]) if at + 1 < len(arguments) else None
                return module is not None and self.is_heavy_rule(module, arguments[at + 2 :], depth + 1)
            if argument.startswith("-") or argument.startswith("+"):
                at += 2 if argument in values else 1
                continue
            if argument in nested:
                return self.is_heavy_rule(nested[argument], arguments[at + 1 :], depth + 1)
            if argument in rule.get("runs", []):
                return self.is_heavy_command(arguments[at + 1 :], depth + 1)
            if argument in rule.get("heavy", []):
                return True
            if light is not None:
                return argument not in light
            script = rule.get("scripts", {}).get(program_name(argument))
            return script is not None and self.is_heavy_rule(script, arguments[at + 1 :], depth + 1)
        return rule.get("bare", False)

    def rule_of(self, name):
        def known(candidate):
            return self.programs.get(self.aliases.get(candidate, candidate))

        rule = known(name)
        if rule is not None:
            return rule
        base = name.rstrip("0123456789.")
        if base.endswith("-"):
            base = base[:-1]
        if base and len(base) < len(name):
            return known(base)
        return None


def after_options(words, start, values):
    at = start
    while at < len(words):
        word = words[at]
        if is_assignment(word):
            at += 1
        elif word.startswith("-") and word != "-":
            at += 2 if word in values else 1
        else:
            break
    return at


def program_name(word):
    name = re.split(r"[/\\]", word)[-1].lower()
    for extension in (".exe", ".cmd", ".bat", ".ps1"):
        if name.endswith(extension):
            return name[: -len(extension)]
    return name


def is_assignment(word):
    name, separator, _ = word.partition("=")
    return bool(separator) and re.match(r"^[A-Za-z_][A-Za-z0-9_]*$", name) is not None


if __name__ == "__main__":
    sys.exit(main(sys.argv))
