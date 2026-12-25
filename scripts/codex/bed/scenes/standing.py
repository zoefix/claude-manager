"""Who stands in a conversation's folder: the tool servers that Codex keeps ready are in the session of its server, and
each command that it runs has one of its own. So the app tells a worktree that somebody uses from one left behind.

Relied on by apps/desktop/guest/claude-gui/worktrees.py
"""
import os

from bed.events import call, message
from bed.processes import table
from bed.scene import WORK, Scene

SERVERS = """
[mcp_servers.plain]
command = "python3"
args = ["-B", "/bed/bed/mcp_server.py"]

[mcp_servers.wrapped]
command = "sh"
args = ["-c", "python3 -B /bed/bed/mcp_server.py; true"]
"""
FOLDER = f"{WORK}/app"
IN_THE_SANDBOX = {"approvalPolicy": "never", "sandboxPolicy": {"type": "workspaceWrite"}}


def standing(words):
    """The processes in the folder with these words in their command line."""
    found = []
    for pid, (_, line) in table().items():
        try:
            if words in line and os.readlink(f"/proc/{pid}/cwd") == FOLDER:
                found.append(pid)
        except OSError:
            pass
    return found


def sessions(words):
    return {os.getsid(pid) for pid in standing(words)}


os.makedirs(FOLDER)
s = Scene("standing", model="gpt-5.5", more=SERVERS)
server, path = s.server()
a = s.join("a", path)
with open(f"/proc/{server.pid}/cmdline", encoding="utf-8") as file:
    s.same("the server is known by its command line", file.read().split("\0")[:2], ["codex", "app-server"])
its_own = os.getsid(server.pid)

s.step("tool servers")
since = a.mark()
th = s.thread(a, cwd=FOLDER)
for name in ("plain", "wrapped"):
    a.until("mcpServer/startupStatus/updated", since, where=lambda p: p["name"] == name and p["status"] == "ready")
s.same("both stand in the folder, one with a shell around it", len(standing("mcp_server.py")), 3)
s.same("all in the server's session", sessions("mcp_server.py"), {its_own})

for title, params in (("everything allowed", {}), ("in the sandbox", IN_THE_SANDBOX)):
    for tty in (False, True):
        s.step(f"a command, {title}{', on a terminal' if tty else ''}")
        s.model.reply(call("c", "exec_command", {"cmd": "sleep 60", "yield_time_ms": 300, "tty": tty}))
        s.model.reply(message("it runs", "m"))
        s.say(a, th, "wait", **params)
        found = sessions("sleep 60")
        s.check("it stands in the folder, and not in the server's session", found and its_own not in found)
        a.ask("thread/backgroundTerminals/clean", {"threadId": th})
s.end()
