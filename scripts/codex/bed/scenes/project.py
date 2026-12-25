"""What the sandbox lets a command do in a real project and in a worktree of one, and what it leaves there.

Relied on by apps/desktop/guest/codex/leftovers.py, crates/cm-daemon/src/crew/engine/codex/open.rs,
crates/cm-chat/src/codex/controls/modes.rs, crates/cm-instance/src/codex/codex-service
"""
import os
import signal
import subprocess

from bed.client import until
from bed.events import call, message, patch
from bed.processes import table
from bed.relay import PLACEHOLDERS
from bed.scene import WORK, Scene

IDENTITY = ("-c", "user.name=a", "-c", "user.email=a@example.com")
COMMIT = f"git {' '.join(IDENTITY)} commit -qm more"
OWN = [".git", "a.txt"]


def git(folder, *words):
    return subprocess.run(["git", "-C", folder, *IDENTITY, *words], capture_output=True, text=True).stdout.strip()


def project(name):
    folder = f"{WORK}/{name}"
    os.makedirs(folder)
    git(folder, "init", "-q", "-b", "main")
    write(f"{folder}/a.txt", "one")
    git(folder, "add", "a.txt")
    git(folder, "commit", "-qm", "first")
    return folder


def write(path, words):
    with open(path, "w") as file:
        file.write(words + "\n")


def worktree(main, tree):
    """What `git worktree add` makes, but `.git` leads there by a relative path. The box's home may be in a folder
    that is shared with a Mac: Claude Manager's own guard takes a `.git` away there that leads out of the folder."""
    place = f"{main}/.git/worktrees/side"
    os.makedirs(place)
    os.makedirs(tree)
    git(main, "branch", "side")
    write(f"{place}/HEAD", "ref: refs/heads/side")
    write(f"{place}/commondir", "../..")
    write(f"{place}/gitdir", f"{tree}/.git")
    write(f"{tree}/.git", f"gitdir: {os.path.relpath(place, tree)}")
    git(tree, "reset", "-q", "--hard")


def command(words, **more):
    return call("c1", "exec_command", {"cmd": words, **more})


def one(thread, parts):
    """A turn in which the model calls a tool: how the item ended, and what it printed."""
    s.model.reply(parts)
    s.model.reply(message("went on", "m"))
    since, _, _ = s.drive(a, thread, "go", [{"decision": "decline"}])
    s.model.clear()
    ended = [i for i in s.items(a, since) if i["type"] in ("commandExecution", "fileChange")]
    return ended[0]["status"] if ended else None, (ended[0].get("aggregatedOutput") or "") if ended else ""


s = Scene("project", model="gpt-5.5")
program, where = s.server()
a = s.join("a", where)
for sandbox, seen, left, went in (
        ("read-only", OWN, OWN, ["failed", "failed", "failed", "failed", "failed", "declined"]),
        ("workspace-write", [*PLACEHOLDERS, "a.txt"], [*OWN, "b.txt", "c.txt"],
         ["completed", "failed", "failed", "failed", "failed", "completed"])):
    s.step(f"{sandbox}, on-request")
    folder = project(f"p-{sandbox}")
    th = s.thread(a, cwd=folder, approvalPolicy="on-request", sandbox=sandbox)
    s.same("what a command sees there", one(th, command("ls -A"))[1].split(), seen)
    came = [one(th, command(words))[0] for words in (
        "echo two > b.txt", "echo x > ../beside.txt",
        f"git add a.txt && echo more >> a.txt && git add a.txt && {COMMIT}",
        "mkdir -p .codex && echo x > .codex/x", "echo x > .git/hooks/pre-commit")]
    came.append(one(th, patch("p1", "*** Begin Patch\n*** Add File: c.txt\n+x\n*** End Patch\n"))[0])
    s.same("a file, one beside the project, a commit, .codex, a git hook, a file change", came, went)
    s.same("afterwards nothing of the sandbox's own is left", sorted(os.listdir(folder)), left)

s.step("a worktree of the project, workspace-write")
main, tree = project("main"), f"{WORK}/tree"
worktree(main, tree)
th = s.thread(a, cwd=tree, approvalPolicy="on-request", sandbox="workspace-write")
s.same("git can read there", one(th, command("git status --short --branch")), ("completed", "## side\n"))
s.same("a file can be written", one(th, command("echo two > b.txt"))[0], "completed")
s.same("nothing can be committed",
       (one(th, command(f"git add b.txt && {COMMIT}"))[0], git(tree, "rev-list", "--count", "HEAD")), ("failed", "1"))

s.step("the server killed in the middle of a command")
folder = project("killed")
th = s.thread(a, cwd=folder, approvalPolicy="on-request", sandbox="workspace-write")
s.model.reply(command("echo begun > begun.txt; sleep 4; echo done > done.txt", yield_time_ms=20000))
s.say(a, th, "go", wait=False)
until(lambda: os.path.exists(f"{folder}/begun.txt"))
program.send_signal(signal.SIGKILL)
program.wait()
until(lambda: not any("done.txt" in line for _, line in table().values()))
s.check("its command ends with it",
        os.path.exists(f"{folder}/begun.txt") and not os.path.exists(f"{folder}/done.txt"))
s.end()
