"""Through our relay: everything the daemon asks, with the fields it asks it with. What its own tests play again.

Relied on by crates/cm-daemon/src/chat/codex/runner.rs, crates/cm-daemon/src/chat/codex/lifecycle.rs,
crates/cm-chat/src/codex/conversation/link.rs, apps/desktop/guest/codex/relay.py
"""
import base64
import os
import signal
import struct
import time
import zlib

from bed.client import until
from bed.events import call, message
from bed.scene import Scene
from bed.relay import project, relay, running

LONG = "echo x > begun.txt; sleep 47.3"
SETTINGS = {"config": {"shell_environment_policy.set": {"CM_TOOLS": "on"}}}
ASKS = {"approvalPolicy": "on-request", "approvalsReviewer": "user", "sandbox": "workspace-write"}
PAGE = {"limit": 20, "itemsView": "full"}


def picture():
    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))
    rows = b"".join(b"\0" + b"\xc0\x40\x20" * 8 for _ in range(8))
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", 8, 8, 8, 2, 0, 0, 0)) + \
        chunk(b"IDAT", zlib.compress(rows)) + chunk(b"IEND", b"")


def start(client, folder, settings):
    return client.result("thread/start", {"cwd": folder, **settings, **SETTINGS})["thread"]["id"]


def resume(client, thread, folder, settings):
    asked = {"threadId": thread, "cwd": folder, "excludeTurns": True, "initialTurnsPage": PAGE, **settings, **SETTINGS}
    return client.ask("thread/resume", asked)


def say(client, thread, key, words, **more):
    given = words if isinstance(words, list) else [{"type": "text", "text": words}]
    since = client.mark()
    asked = {"threadId": thread, "clientUserMessageId": key, "input": given, **more}
    return since, client.result("turn/start", asked)["turn"]["id"]


def over(client, since, turn):
    ended = client.until("turn/completed", since, where=lambda params: params["turn"]["id"] == turn)
    return ended and ended["params"]["turn"]["status"]


def at_work(client, since, folder):
    """Its command runs, was told of, and goes on by itself once its turn is interrupted."""
    until(lambda: os.path.exists(f"{folder}/begun.txt"))
    client.until("item/started", since, where=lambda params: params["item"]["type"] == "commandExecution")
    time.sleep(0.5)


def killed(client):
    client.program.send_signal(signal.SIGKILL)
    client.program.wait()


s = Scene("relay_engine", model="gpt-5.5")
server, _ = s.server()

s.step("talks, asks, is told no, sends a picture")
folder = project("talk")
images = os.path.expanduser("~/.cache/cm/codex-images/talk")
a = relay(s, "talk", folder, images=images)
talk = start(a, folder, ASKS)
s.model.reply(message("Hello there, what shall we do?", "m1"))
s.same("a message is answered", over(a, *say(a, talk, "k1", "hello")), "completed")
for key, file, decision in (("k2", "first.txt", "accept"), ("k3", "second.txt", "decline")):
    s.model.reply(call(f"c-{key}", "exec_command", {
        "cmd": f"echo yes > {file}", "sandbox_permissions": "require_escalated",
        "justification": f"May I write {file}?"}))
    s.model.reply(message("Done with it." if decision == "accept" else "Then not.", f"m-{key}"))
    since, turn = say(a, talk, key, f"write {file}")
    a.answer(a.question(), {"decision": decision})
    s.same(f"{decision}: the turn goes on to its end", over(a, since, turn), "completed")
s.same("only the command that was accepted ran",
       [os.path.exists(f"{folder}/{file}") for file in ("first.txt", "second.txt")],
       [True, False])
a.send({"type": "store_image", "id": "picture-1", "media": "image/png",
        "data": base64.b64encode(picture()).decode(), "offset": 0, "isLast": True})
stored = a.told("image_stored")
s.model.reply(message("A brown square.", "m4"))
given = [{"type": "localImage", "path": stored["path"]}, {"type": "text", "text": "what is it"}]
s.same("a turn with a picture goes through", over(a, *say(a, talk, "k4", given)), "completed")
a.send({"type": "list_files", "requestId": "ask-1", "query": "first", "limit": 5})
s.same("the relay finds a file", [each["path"] for each in a.told("files")["entries"]], ["first.txt"])

s.step("a copy of it")
b = relay(s, "fork", folder)
answer = b.result("thread/fork", {"threadId": talk, "cwd": folder, "excludeTurns": True, **ASKS, **SETTINGS})
copy = answer["thread"]["id"]
read = b.result("thread/turns/list", {"threadId": copy, **PAGE})
s.same("a copy has the same turns", [turn["items"][0]["clientId"] for turn in read["data"]], ["k4", "k3", "k2", "k1"])
s.model.reply(message("Here we part.", "m5"))
s.same("a copy goes its own way", over(b, *say(b, copy, "k1", "another way")), "completed")
b.end()
a.end()

s.step("stopped, and it goes on")
folder = project("stopped")
c = relay(s, "stop", folder)
th = start(c, folder, ASKS)
s.model.reply(call("long-1", "exec_command", {"cmd": LONG, "yield_time_ms": 20000}))
since, turn = say(c, th, "k1", "take your time")
at_work(c, since, folder)
c.result("turn/interrupt", {"threadId": th, "turnId": turn})
s.same("a stop interrupts the turn", over(c, since, turn), "interrupted")
listed = c.result("thread/backgroundTerminals/list", {"threadId": th})["data"]
s.same("the command of a stopped turn goes on, and is listed", [each["itemId"] for each in listed], ["long-1"])
for each in listed:
    c.result("thread/backgroundTerminals/terminate", {"threadId": th, "processId": each["processId"]})
c.until("item/completed", since, where=lambda params: params["item"]["id"] == "long-1")
c.send({"type": "tidy"})
s.check("a command that is terminated is gone", until(lambda: not running("sleep 47.3")))
s.model.reply(message("Quicker now.", "m6"))
s.same("the next turn runs after a stop", over(c, *say(c, th, "k2", "be quick")), "completed")
c.end()

s.step("ended in the middle of a turn, then taken up again")
folder = project("closed")
d = relay(s, "close", folder)
th = start(d, folder, ASKS)
s.model.reply(call("long-2", "exec_command", {"cmd": LONG, "yield_time_ms": 20000}))
since, turn = say(d, th, "k1", "take your time")
at_work(d, since, folder)
d.result("turn/interrupt", {"threadId": th, "turnId": turn})
s.same("a stop interrupts the turn", over(d, since, turn), "interrupted")
d.result("thread/backgroundTerminals/clean", {"threadId": th})
d.until("item/completed", since, where=lambda params: params["item"]["id"] == "long-2")
d.send({"type": "tidy"})
s.check("thread/backgroundTerminals/clean ends its command", until(lambda: not running("sleep 47.3")))
d.end()
e = relay(s, "resume", folder)
answer = resume(e, th, folder, ASKS)["result"]
s.same("the page has the turn as it ended",
       [(turn["status"], turn["items"][0]["clientId"]) for turn in answer["initialTurnsPage"]["data"]],
       [("interrupted", "k1")])
s.model.reply(message("Where were we?", "m7"))
s.same("a conversation that was ended in the middle of a turn goes on",
       over(e, *say(e, th, "k2", "go on")), "completed")
e.end()

s.step("the relay breaks while the answer comes, then with a question open")
folder = project("broken")
f = relay(s, "break", folder)
th = start(f, folder, ASKS)
s.model.reply(message(" ".join(f"word{i}" for i in range(90)), "m8", pause=0.03))
since, turn = say(f, th, "k1", "a long answer")
f.until("item/agentMessage/delta", since)
killed(f)
time.sleep(0.3)
g = relay(s, "back", folder)
answer = resume(g, th, folder, ASKS)["result"]
s.same("a turn runs on though its relay broke", answer["thread"]["status"]["type"], "active")
s.same("the new relay hears the end of that turn", over(g, 0, turn), "completed")
s.same("no command is listed where none ran", g.result("thread/backgroundTerminals/list", {"threadId": th})["data"], [])
s.model.reply(call("c-9", "exec_command", {
    "cmd": "echo yes > late.txt", "sandbox_permissions": "require_escalated",
    "justification": "May I write late.txt?"}))
s.model.reply(message("Written after all.", "m9"))
since, turn = say(g, th, "k2", "write late.txt")
g.question()
killed(g)
h = relay(s, "asked_again", folder)
resume(h, th, folder, ASKS)
h.answer(h.question(), {"decision": "accept"})
s.check("an open question comes again to a new relay, and its answer counts",
        over(h, 0, turn) == "completed" and os.path.exists(f"{folder}/late.txt"))
h.end()

s.step("the server goes: one nothing was said in is forgotten, the other is not")
folder = project("blank")
i = relay(s, "blank", folder)
blank = start(i, folder, ASKS)
server.kill(), server.wait()
s.check("the relay says that the server is gone", bool(i.told("closed")))
s.server()
j = relay(s, "blank_back", folder)
answer = resume(j, blank, folder, ASKS)
s.check("a new server refuses a conversation nobody spoke in, in the words the app knows",
        "no rollout found" in answer.get("error", {}).get("message", ""))
s.check("a conversation begun in its place has another id", start(j, folder, ASKS) != blank)
s.end()
