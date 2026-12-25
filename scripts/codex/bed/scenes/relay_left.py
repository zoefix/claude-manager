"""Through our relay: what the server goes on with while no relay is there.

Relied on by crates/cm-daemon/src/chat/codex/lifecycle.rs, crates/cm-chat/src/codex/conversation/link.rs
"""
import json
import os
import signal

from bed.client import until
from bed.events import call, message
from bed.scene import Scene
from bed.relay import project, relay

WAIT = "echo x > begun.txt; until [ -e go.txt ]; do sleep 0.1; done"
SETTINGS = {"config": {"shell_environment_policy.set": {"CM_TOOLS": "on"}}}
ASKS = {"approvalPolicy": "on-request", "approvalsReviewer": "user", "sandbox": "workspace-write"}
PAGE = {"limit": 20, "itemsView": "full"}


def words(thread, key, text, **more):
    return {"threadId": thread, "clientUserMessageId": key, "input": [{"type": "text", "text": text}], **more}


def start(client, folder):
    return client.result("thread/start", {"cwd": folder, **ASKS, **SETTINGS})["thread"]["id"]


def resume(client, thread, folder):
    asked = {"threadId": thread, "cwd": folder, "excludeTurns": True, "initialTurnsPage": PAGE, **ASKS, **SETTINGS}
    return client.result("thread/resume", asked)["initialTurnsPage"]["data"]


def say(client, thread, key, text):
    since = client.mark()
    return since, client.result("turn/start", words(thread, key, text))["turn"]["id"]


def over(client, since, turn):
    ended = client.until("turn/completed", since, where=lambda params: params["turn"]["id"] == turn)
    return ended and ended["params"]["turn"]["status"]


def killed(client):
    client.program.send_signal(signal.SIGKILL)
    client.program.wait()


def terminals(client, thread):
    """As the daemon asks when it takes a conversation up."""
    client.result("thread/backgroundTerminals/list", {"threadId": thread})


def steered(name, waits):
    """The model runs a command that waits, a message goes into its turn, and the relay goes."""
    folder = project(name)
    client = relay(s, name, folder)
    thread = start(client, folder)
    s.model.reply(call(waits, "exec_command", {"cmd": WAIT, "yield_time_ms": 25000}))
    since, turn = say(client, thread, "k1", "take your time")
    until(lambda: os.path.exists(f"{folder}/begun.txt"))
    client.until("item/started", since, where=lambda params: params["item"]["type"] == "commandExecution")
    client.result("turn/steer", words(thread, "k2", "and count it", expectedTurnId=turn))
    killed(client)
    return folder, thread, turn


s = Scene("relay_left", model="gpt-5.5")
server, path = s.server()

s.step("a message goes into the turn that runs, and the relay goes before the model reads it")
folder, th, turn = steered("steered", "wait-1")
s.model.reply(message("Taken my time, and counted.", "m1"))
b = relay(s, "steered_back", folder)
turns = resume(b, th, folder)
s.check("the turn still runs", [each["status"] for each in turns] == ["inProgress"])
s.check("the message is not in its history", "k2" not in json.dumps(turns))
terminals(b, th)
open(f"{folder}/go.txt", "w").close()
s.check("it ends", over(b, 0, turn) == "completed")
given = json.dumps([each for each in s.asked()["input"] if each.get("role") == "user"], ensure_ascii=False)
s.check("the model was given the message once", given.count("and count it") == 1)
b.end()

s.step("the turn ends while no relay is there")
folder = project("left")
c = relay(s, "left", folder)
th = start(c, folder)
s.model.reply(message(" ".join(f"word{i}" for i in range(40)), "m2", pause=0.03))
since, turn = say(c, th, "k1", "a long answer")
c.until("item/agentMessage/delta", since)
killed(c)
watch = s.join("watch", path)
asked = {"threadId": th, "limit": 1, "itemsView": "full"}
last = lambda: watch.result("thread/turns/list", asked)["data"][0]
s.check("it ends by itself", until(lambda: last()["status"] == "completed"))
d = relay(s, "left_back", folder)
turns = resume(d, th, folder)
s.check("the history has its end", [each["status"] for each in turns] == ["completed"])
terminals(d, th)
s.model.reply(message("You are welcome.", "m3"))
s.check("it goes on", over(d, *say(d, th, "k2", "thanks")) == "completed")
d.end()

s.step("a message goes into the turn that runs, and the server goes with the relay")
folder, th, turn = steered("lost", "wait-2")
server.kill(), server.wait()
s.model.clear()
s.server()
e = relay(s, "lost_back", folder)
turns = resume(e, th, folder)
s.check("the turn was cut off", [each["status"] for each in turns] == ["interrupted"])
s.check("the message is not in its history", "k2" not in json.dumps(turns))
terminals(e, th)
s.model.reply(message("Counted now.", "m4"))
s.check("sent again, it is answered", over(e, *say(e, th, "k2", "and count it")) == "completed")
e.end()
s.end()
