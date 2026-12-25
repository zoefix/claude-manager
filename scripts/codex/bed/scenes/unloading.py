"""When the service lets go of a conversation that nobody has open, and what leaves with it: the programs that stand in
its folder, those the service keeps ready for it as well as the commands left running.

Relied on by crates/cm-daemon/src/chat/codex/left.rs, crates/cm-daemon/src/chat_host/codex_turns.rs,
crates/cm-daemon/src/mcp/codex/spelling.rs, apps/desktop/guest/claude-gui/worktrees.py
"""
import os
import time

from bed.client import until
from bed.events import call, message
from bed.scene import WORK, Scene

NOTES = ["-B", "/bed/bed/mcp_server.py"]
TREE = f"{WORK}/app/tree"
os.makedirs(TREE)

# How long nobody may have it open: a minute, if nothing else is said.
s = Scene("unloading", model="gpt-5.5", top="thread_unload_delay_secs = 1",
          more=f'[mcp_servers.anywhere]\ncommand = "python3"\nargs = ["{NOTES[0]}", "{NOTES[1]}"]\n')
_, path = s.server()
a = s.join("a", path)


def about(pid):
    """A process's parent, its session, and its command line."""
    fields = open(f"/proc/{pid}/stat").read().rsplit(")", 1)[1].split()
    return int(fields[1]), int(fields[3]), open(f"/proc/{pid}/cmdline", "rb").read().decode().rstrip("\0").split("\0")


def is_services(pid):
    """Whether it is somewhere below the service, in the same session: what a conversation started never is."""
    parent, session, _ = about(pid)
    while parent:
        above, its_session, line = about(parent)
        if its_session != session:
            return False
        if os.path.basename(line[0]) == "codex" and "app-server" in line:
            return True
        parent = above
    return False


def standing(folder):
    """What stands in a folder, by its command line, and whether it is the service's."""
    found = []
    for pid in filter(str.isdigit, os.listdir("/proc")):
        try:
            if os.readlink(f"/proc/{pid}/cwd") == folder:
                found.append((" ".join(about(pid)[2]), is_services(pid)))
        except OSError:
            pass
    return found


def notes(folder):
    return [ours for line, ours in standing(folder) if "mcp_server.py" in line]


def is_let_go(thread, since):
    """Whether that is told."""
    return a.until("thread/status/changed", since,
                   where=lambda p: (p["threadId"], p["status"]["type"]) == (thread, "notLoaded"))


def begin(thread, words, cmd):
    """A turn whose command the model waits for."""
    s.model.reply(call(f"c-{words}", "exec_command", {"cmd": cmd, "yield_time_ms": 25000}),
                  when=lambda body: words in str(body))
    since, _ = s.say(a, thread, words, wait=False)
    return since


s.step("which programs stand in its folder")
since = a.mark()
th = s.thread(a, cwd=TREE, config={"mcp_servers": {"given": {"command": "python3", "args": NOTES, "cwd": WORK}}})
for name in ("anywhere", "given"):
    a.until("mcpServer/startupStatus/updated", since,
            where=lambda p: (p.get("name"), p.get("status")) == (name, "ready"))
s.same("an MCP server does that has no folder of its own; one that is given another stands in that",
       [len(notes(TREE)), len(notes(WORK))], [1, 1])
for policy in ("dangerFullAccess", "workspaceWrite"):
    s.model.reply(call(f"c-{policy}", "exec_command", {"cmd": "sleep 60", "yield_time_ms": 300}))
    s.model.reply(message("it runs", f"m-{policy}"))
    s.say(a, th, "begin", sandboxPolicy={"type": policy})
others = [(line, ours) for line, ours in standing(TREE) if "mcp_server.py" not in line]
s.same("so do commands that were left running", [line for line, _ in others if line == "sleep 60"], ["sleep 60"] * 2)
s.same("the server is in the session of the service, and no command is, in the sandbox or not",
       [notes(TREE), {ours for _, ours in others}], [[True], {False}])

s.step("everybody left")
since = a.mark()
a.result("thread/unsubscribe", {"threadId": th})
s.check("the service lets go of it, though commands of it run", is_let_go(th, since))
until(lambda: not standing(TREE))
s.same("and all that stood there leaves with it", standing(TREE), [])

s.step("everybody left while it was at work")
asking = s.thread(a, cwd=TREE, approvalPolicy="untrusted")
begin(asking, "may I", "touch asked")
s.check("one waits for an answer", a.question())
busy = s.thread(a, cwd=TREE)
since = begin(busy, "take your time", f"until [ -e {WORK}/go ]; do sleep 0.1; done")
a.until("item/started", since, where=lambda p: p["item"]["type"] == "commandExecution")
since = a.mark()
for thread in (asking, busy):
    a.result("thread/unsubscribe", {"threadId": thread})
time.sleep(3)
s.same("neither that one nor one with a turn that goes on is let go of",
       sorted(a.result("thread/loaded/list", {})["data"]), sorted([asking, busy]))
s.model.reply(message("I took it", "m1"))
open(f"{WORK}/go", "w", encoding="utf-8").close()
s.check("once the turn is over that is", is_let_go(busy, since))
last = a.result("thread/turns/list", {"threadId": busy, "limit": 1, "itemsView": "notLoaded"})["data"][0]
s.same("and it came to its end", last["status"], "completed")
s.end()
