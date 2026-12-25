"""A client goes in the middle of a turn, or with a question open, or the server itself goes: what the next one
finds, and what it can still answer and stop.

Relied on by crates/cm-chat/src/codex/conversation/link.rs, crates/cm-chat/src/codex/conversation/cards.rs,
crates/cm-chat/src/codex/ending.rs, crates/cm-daemon/src/chat/codex/lifecycle.rs
"""
import os
import time

from bed.events import call, message
from bed.scene import Scene

PAGE = {"limit": 1, "itemsView": "full"}


def over(client, since=0):
    """How the turn ends."""
    ended = client.until("turn/completed", since)
    return ended and ended["params"]["turn"]["status"]


s = Scene("reconnect", model="gpt-5.5")
server, path = s.server()
a = s.join("a", path)
th = s.thread(a, approvalPolicy="untrusted")
s.model.reply(message("hello", "m0"))
s.say(a, th, "hi")

s.step("the only client is killed while the answer comes")
s.model.reply(message(" ".join(f"w{i}" for i in range(120)), "m1", pause=0.02))
since, turn = s.say(a, th, "a long answer", wait=False)
a.until("item/agentMessage/delta", since)
a.end()
time.sleep(0.4)
b = s.join("b", path)
thread = b.result("thread/resume", {"threadId": th})["thread"]
last = thread["turns"][-1]
s.same("thread/resume does not wait for the turn that runs, and tells of it",
       [thread["status"], last["id"], last["status"]], [{"type": "active", "activeFlags": []}, turn, "inProgress"])
listed = b.result("thread/turns/list", {"threadId": th, **PAGE})["data"]
s.same("thread/turns/list tells that the turn runs", [each["status"] for each in listed], ["inProgress"])
again = b.result("thread/resume", {"threadId": th, "excludeTurns": True, "initialTurnsPage": PAGE})
[last] = again["initialTurnsPage"]["data"]
s.same("the page in the answer has the turn that runs, not over", [last["id"], last["status"], last["completedAt"]],
       [turn, "inProgress", None])
s.same("that page has what was said to the model and what it is saying", [item["type"] for item in last["items"]],
       ["userMessage", "agentMessage"])
s.check("what it is saying has the words so far", last["items"][-1].get("text", "").startswith("w0 w1"))
listed = b.result("thread/items/list", {"threadId": th, "limit": 5})["data"]
s.check("thread/items/list answers meanwhile, with each item under `item`",
        listed and all("item" in at for at in listed))
s.same("the turn goes on to its end without anybody", over(b), "completed")
[whole] = [item["text"] for item in s.items(b, 0, "agentMessage")]
s.check("item/completed has the whole text, also from before we came",
        whole.startswith("w0 ") and whole.endswith("w119"))

s.step("killed while a question is open")
s.model.reply(call("k1", "exec_command", {"cmd": "echo yes > asked.txt"}))
s.model.reply(message("written", "m2"))
s.say(b, th, "write it", wait=False)
question = b.question()
b.end()
time.sleep(1)
c = s.join("c", path)
thread = c.result("thread/resume", {"threadId": th, "excludeTurns": True})["thread"]
s.same("the conversation waits for the answer", thread["status"],
       {"type": "active", "activeFlags": ["waitingOnApproval"]})
again = c.question()
s.same("whoever joins is asked the same, under the same id", again and [again["id"], again["method"], again["params"]],
       [question["id"], question["method"], question["params"]])
c.answer(again, {"decision": "accept"})
s.same("the answer of whoever joined later counts", [over(c), os.path.exists("asked.txt")], ["completed", True])

s.step("a question is open and nobody joins for a while; then it is stopped from another connection")
s.model.reply(call("k2", "exec_command", {"cmd": "echo no > never.txt"}))
_, turn = s.say(c, th, "write another", wait=False)
c.question()
c.end()
time.sleep(3)
d = s.join("d", path)
thread = d.result("thread/resume", {"threadId": th, "excludeTurns": True})["thread"]
s.same("a question stays open while nobody is there", thread["status"].get("activeFlags"), ["waitingOnApproval"])
s.check("whoever joins after a while is still asked", d.question())
d.result("turn/interrupt", {"threadId": th, "turnId": turn})
s.same("a stop with the question open ends the turn, and nothing was done",
       [over(d), os.path.exists("never.txt")], ["interrupted", False])
s.model.clear()

s.step("two are asked, and the second answers too late")
e = s.join("e", path)
e.result("thread/resume", {"threadId": th, "excludeTurns": True})
s.model.reply(call("k3", "exec_command", {"cmd": "echo two"}))
s.model.reply(message("ok", "m3"))
since, turn = s.say(d, th, "ask us both", wait=False)
question, same = d.question(), e.question()
s.same("both are asked under the same id", same and same["id"], question["id"])
d.answer(question, {"decision": "accept"})
s.same("the first answer counts", [over(d, since), over(e)], ["completed", "completed"])
s.same("the other client hears that the question is answered", s.named(e, 0, "serverRequest/resolved"),
       [{"threadId": th, "requestId": question["id"]}])
heard = d.mark(), e.mark()
e.answer(same, {"decision": "cancel"})
time.sleep(0.5)
after = [note["method"] for note in d.notes[heard[0]:] + e.notes[heard[1]:]]
s.same("an answer that comes too late changes nothing",
       [name for name in after if name.startswith(("item/", "turn/", "error"))], [])

s.step("everybody leaves")
d.end(), e.end()
time.sleep(1)
f = s.join("f", path)
s.check("with every client gone the server stays, and keeps the conversation open",
        server.poll() is None and th in f.result("thread/loaded/list")["data"])

s.step("the server itself is killed in the middle of a turn")
f.result("thread/resume", {"threadId": th, "excludeTurns": True})
s.model.reply(message(" ".join(["slow"] * 200), "m4", pause=0.02))
since, turn = s.say(f, th, "the last one", wait=False)
f.until("item/agentMessage/delta", since)
server.kill(), server.wait()
f.until("nothing", 0, 10)
s.check("the connection ends with the server", f.gone)
_, path = s.server()
g = s.join("g", path)
last = g.result("thread/resume", {"threadId": th})["thread"]["turns"][-1]
s.same("a turn the server was killed in is interrupted, and has no time of its end",
       [last["id"], last["status"], last["completedAt"]],
       [turn, "interrupted", None])
s.model.clear()
s.model.reply(message("here again", "m5"))
_, done = s.say(g, th, "go on")
s.same("the conversation goes on in a new server", done and done["status"], "completed")

s.step("without a socket: an app-server on pipes, whose client goes away")
h = s.app("h")
own = s.thread(h)
s.model.reply(message(" ".join(["slow"] * 200), "m6", pause=0.02))
since, _ = s.say(h, own, "a long answer", wait=False)
h.until("item/agentMessage/delta", since)
h.end()
s.same("an app-server on pipes ends by itself with its client", h.program.poll(), 0)
g.result("thread/resume", {"threadId": own, "excludeTurns": True})
listed = g.result("thread/turns/list", {"threadId": own, **PAGE})["data"]
s.same("the turn of a server that ended with its client is interrupted",
       [each["status"] for each in listed], ["interrupted"])
s.end()
