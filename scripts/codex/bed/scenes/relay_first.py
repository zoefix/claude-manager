"""Through our relay: a new conversation is given its first message, and the relay goes before anybody hears that
its turn began. Whoever comes next can tell whether the server has it.

Relied on by crates/cm-daemon/src/chat/codex/lifecycle.rs, crates/cm-chat/src/codex/conversation/link.rs
"""
import json
import os
import signal
import time

from bed.client import until
from bed.events import call, message
from bed.scene import Scene
from bed.relay import project, relay

WAIT = "echo x > begun.txt; until [ -e go.txt ]; do sleep 0.1; done"
FIRST = "the first words"
SETTINGS = {"config": {"shell_environment_policy.set": {"CM_TOOLS": "on"}}}
ASKS = {"approvalPolicy": "on-request", "approvalsReviewer": "user", "sandbox": "workspace-write"}
PAGE = {"limit": 20, "itemsView": "full"}


def words(thread, key, text):
    return {"threadId": thread, "clientUserMessageId": key, "input": [{"type": "text", "text": text}]}


def start(client, folder):
    return client.result("thread/start", {"cwd": folder, **ASKS, **SETTINGS})["thread"]["id"]


def resume(client, thread, folder):
    asked = {"threadId": thread, "cwd": folder, "excludeTurns": True, "initialTurnsPage": PAGE, **ASKS, **SETTINGS}
    return client.ask("thread/resume", asked)


def turns_of(answer):
    return answer["result"]["initialTurnsPage"]["data"]


def say(client, thread, key, text):
    since = client.mark()
    return since, client.result("turn/start", words(thread, key, text))["turn"]["id"]


def over(client, since, turn):
    ended = client.until("turn/completed", since, where=lambda params: params["turn"]["id"] == turn)
    return ended and ended["params"]["turn"]["status"]


def given_unheard(client, thread):
    """Gives it the first message; nothing the server says from here on is heard."""
    record = client.record
    client.record = lambda name, side, said: side == "client" and record(name, side, said)
    client.send({"id": 77, "method": "turn/start", "params": words(thread, "k1", FIRST)})


def killed(client):
    client.program.send_signal(signal.SIGKILL)
    client.program.wait()


def begun(name, waits):
    folder = project(name)
    client = relay(s, name, folder)
    thread = start(client, folder)
    s.model.reply(call(waits, "exec_command", {"cmd": WAIT, "yield_time_ms": 25000}))
    given_unheard(client, thread)
    s.check("the turn began", until(lambda: os.path.exists(f"{folder}/begun.txt")))
    killed(client)
    return folder, thread


s = Scene("relay_first", model="gpt-5.5")
server, path = s.server()

s.step("the turn begins, and the next relay takes the conversation up")
folder, th = begun("first", "wait-1")
s.model.reply(message("There you are.", "m1"))
b = relay(s, "first_back", folder)
turns = turns_of(resume(b, th, folder))
s.check("the turn runs", [each["status"] for each in turns] == ["inProgress"])
s.check("the message is in its history", "k1" in json.dumps(turns))
b.result("thread/backgroundTerminals/list", {"threadId": th})
open(f"{folder}/go.txt", "w").close()
s.check("it ends", over(b, 0, turns[0]["id"]) == "completed")
s.model.reply(message("You are welcome.", "m2"))
s.check("it goes on", over(b, *say(b, th, "k2", "thanks")) == "completed")
b.end()

s.step("the turn begins, and the server goes with the relay")
folder, th = begun("first_lost", "wait-2")
server.kill(), server.wait()
s.model.clear()
server, path = s.server()
c = relay(s, "first_lost_back", folder)
turns = turns_of(resume(c, th, folder))
s.check("the turn was cut off", [each["status"] for each in turns] == ["interrupted"])
s.check("the message is in its history", "k1" in json.dumps(turns))
c.result("thread/backgroundTerminals/list", {"threadId": th})
s.model.reply(message("On we go.", "m3"))
s.check("it goes on", over(c, *say(c, th, "k2", "go on")) == "completed")
c.end()

s.step("the server goes before it takes the message")
folder = project("never")
d = relay(s, "never", folder)
th = start(d, folder)
server.send_signal(signal.SIGSTOP)
given_unheard(d, th)
time.sleep(0.5)
server.kill(), server.wait()
killed(d)
s.server()
e = relay(s, "never_back", folder)
s.check("nobody knows the conversation", "error" in resume(e, th, folder))
s.model.reply(message("Here at last.", "m4"))
another = start(e, folder)
s.check("another conversation", another != th)
s.check("sent again, it is answered", over(e, *say(e, another, "k1", FIRST)) == "completed")
e.end()
s.end()
