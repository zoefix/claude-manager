"""Through our relay: the server is killed in the middle of a command. The relay says so and ends; a new server and a
new relay go on.

Relied on by apps/desktop/guest/codex/relay.py, crates/cm-daemon/src/chat/codex/breakage.rs,
crates/cm-chat/src/codex/ending.rs
"""
import os
import time

from bed.client import PATIENCE, until
from bed.events import call, message
from bed.scene import Scene
from bed.relay import placeholders, project, relay, running

s = Scene("relay_killed", model="gpt-5.5")
server, _ = s.server()
folder = project("killed")
a = relay(s, "a", folder)
th = s.thread(a, cwd=folder, approvalPolicy="on-request", sandbox="workspace-write")
s.model.reply(message("hello", "m0"))
s.say(a, th, "hi")

s.step("killed while a command runs")
s.model.reply(call("c1", "exec_command", {"cmd": "echo x > begun.txt; sleep 34.1", "yield_time_ms": 20000}))
_, turn = s.say(a, th, "go", wait=False)
until(lambda: os.path.exists(f"{folder}/begun.txt"))
server.kill(), server.wait()
s.check("the relay says that the server is gone", a.told("closed") is not None)
s.same("the relay then ends by itself, quietly", (a.program.wait(PATIENCE), a.errors()), (0, ""))
s.check("the project has nothing new in it unless the command still runs",
        running("sleep 34.1") == 1 or not placeholders(folder))
s.model.clear()

s.step("a relay with no server to join waits for one")
b = relay(s, "b", folder)
time.sleep(0.7)
s.server()
s.check("a relay that was there first joins the server as it comes", b.told("ready") is not None)
answer = b.result("thread/resume", {"threadId": th})
last = answer["thread"]["turns"][-1]
s.same("after a restart nothing runs: the turn is interrupted, without a time of its end",
       [answer["thread"]["status"]["type"], last["id"], last["status"], last["completedAt"]],
       ["idle", turn, "interrupted", None])
s.same("after a restart the history has what was asked, but not the command that ran",
       [item["type"] for item in last["items"]],
       ["userMessage"])
s.model.reply(message("here again", "m5"))
_, done = s.say(b, th, "go on")
s.same("a conversation whose server was killed goes on", done["status"], "completed")
s.end()
