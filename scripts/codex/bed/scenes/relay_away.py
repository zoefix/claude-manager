"""Through our relay: the person closes a conversation while its relay is gone and the server works on.

Relied on by crates/cm-daemon/src/chat/codex/left.rs, apps/desktop/guest/codex/leftovers.py
"""
import os
import signal

from bed.client import until
from bed.events import call
from bed.scene import Scene
from bed.relay import placeholders, project, relay, running

LONG = "echo x > begun.txt; sleep 48.6"
SETTINGS = {"config": {"shell_environment_policy.set": {"CM_TOOLS": "on"}}}
ASKS = {"approvalPolicy": "on-request", "approvalsReviewer": "user", "sandbox": "workspace-write"}
PAGE = {"limit": 20, "itemsView": "full"}

s = Scene("relay_away", model="gpt-5.5")
s.server()

s.step("the model runs a command, and the relay goes")
folder = project("away")
a = relay(s, "away", folder)
th = a.result("thread/start", {"cwd": folder, **ASKS, **SETTINGS})["thread"]["id"]
s.model.reply(call("long-1", "exec_command", {"cmd": LONG, "yield_time_ms": 25000}))
since = a.mark()
given = {"threadId": th, "clientUserMessageId": "k1", "input": [{"type": "text", "text": "take your time"}]}
turn = a.result("turn/start", given)["turn"]["id"]
until(lambda: os.path.exists(f"{folder}/begun.txt"))
a.until("item/started", since, where=lambda params: params["item"]["type"] == "commandExecution")
a.program.send_signal(signal.SIGKILL)
a.program.wait()
s.check("the command runs on", running("sleep 48.6") == 1)

s.step("the next relay only stops what runs")
b = relay(s, "away_closed", folder)
asked = {"threadId": th, "cwd": folder, "excludeTurns": True, "initialTurnsPage": PAGE, **ASKS, **SETTINGS}
turns = b.result("thread/resume", asked)["initialTurnsPage"]["data"]
s.check("the turn still runs", [each["status"] for each in turns] == ["inProgress"])
b.ask("turn/interrupt", {"threadId": th, "turnId": turn})
ended = b.until("turn/completed", 0, where=lambda params: params["turn"]["id"] == turn)
s.check("the turn is stopped", ended["params"]["turn"]["status"] == "interrupted")
b.ask("thread/backgroundTerminals/clean", {"threadId": th})
b.send({"type": "tidy"})
s.check("its command is gone", until(lambda: running("sleep 48.6") == 0))
s.check("nothing is left in the project", until(lambda: placeholders(folder) == []))
b.end()
s.end()
