"""A conversation that begins as a copy of another one: what `thread/fork` answers, and what the copy's history holds.

Relied on by crates/cm-daemon/src/chat/codex/ask.rs, crates/cm-chat/src/codex/conversation/link.rs,
crates/cm-chat/src/codex/conversation/history.rs
"""
import time

from bed.events import call, message, patch, reasoning
from bed.scene import Scene

s = Scene("engine_fork", model="gpt-5.5")
NOBODY = "01a00000-0000-7000-8000-000000000000"
PAGE = {"limit": 20, "itemsView": "full"}


def turns(client, thread, **more):
    return client.result("thread/turns/list", {"threadId": thread, **PAGE, **more})


def ids(page):
    return [turn["id"] for turn in page["data"]]


def about(client, thread, since=0):
    """What a client heard of a conversation, but for how it stands and what was read of it."""
    heard = [n for n in client.notes[since:] if (n.get("params") or {}).get("threadId") == thread]
    return [n["method"] for n in heard if n["method"] not in ("thread/status/changed", "thread/readState/changed")]


def say(client, thread, words, mine, *replies):
    for reply in replies:
        s.model.reply(*reply)
    since, ended = s.say(client, thread, words, clientUserMessageId=mine)
    time.sleep(0.2)
    return since, ended["id"]


server, path = s.server()
a = s.join("a", path)

s.step("three turns")
th = s.thread(a, approvalPolicy="on-request", sandbox="workspace-write")
_, first = say(a, th, "first", "mine-1",
               [reasoning("thinking", "r1"), call("c1", "exec_command", {"cmd": "echo one"})],
               [message("first answer", "m1")])
_, second = say(a, th, "second", "mine-2",
                [patch("p1", "*** Begin Patch\n*** Add File: two.txt\n+two\n*** End Patch\n")],
                [message("second answer", "m2")])
_, third = say(a, th, "third", "mine-3", [message("third answer", "m3")])

s.step("another client makes a copy up to the third turn, and asks for a page in the same request")
b = s.join("b", path)
made = b.result("thread/fork", {
    "threadId": th, "beforeTurnId": third, "excludeTurns": True, "initialTurnsPage": PAGE,
    "approvalPolicy": "on-request", "approvalsReviewer": "user", "sandbox": "workspace-write"})
copy = made["thread"]["id"]
s.check("the copy has an id of its own", copy != th)
s.same("a copy stands still, and its preview is the first message of the original",
       [made["thread"]["status"], made["thread"]["preview"]], [{"type": "idle"}, "first"])
s.check("a page asked for with thread/fork is not refused, and does not come either",
        "initialTurnsPage" not in made and made["thread"]["turns"] == [])
time.sleep(0.5)

s.step("thread/turns/list of the copy")
old, new = turns(b, th), turns(b, copy)
s.same("the copy ends before the turn named, and is told the newest first", ids(new), [second, first])
s.check("each turn of the copy is word for word the one of the original, ids and all", new["data"] == old["data"][1:])
s.same("the messages in a copy keep the names the client gave them",
       [i["clientId"] for t in new["data"] for i in t["items"] if i["type"] == "userMessage"], ["mine-2", "mine-1"])

s.step("something said in the copy")
at = a.mark()
since, own = say(b, copy, "another third", "mine-4", [message("in the copy", "m4")])
s.check("whoever made the copy hears all that is said in it, with no request for that",
        "turn/completed" in about(b, copy, since))
s.same("whoever has only the original hears nothing of the copy", about(a, copy, at), [])
told = str(s.asked()["input"])
s.check("in a copy the model hears what was said up to there, and nothing from after",
        "first answer" in told and "second answer" in told and "third answer" not in told)
s.same("the copy's history has its own turn first, then the two it was given",
       ids(turns(b, copy)), [own, second, first])
pages, cursor = [], None
while len(pages) < 5:
    page = turns(b, copy, limit=1, cursor=cursor)
    pages.append(ids(page))
    cursor = page["nextCursor"]
    if not cursor:
        break
s.same("read one by one with nextCursor the copy has the same three", pages, [[own], [second], [first]])
s.check("the original stays as it was", turns(b, th) == old)

s.step("a copy from before the first turn: empty")
made = b.result("thread/fork", {"threadId": th, "beforeTurnId": first, "excludeTurns": True})
empty = made["thread"]["id"]
s.same("a copy from before the first turn has no turns and an empty preview, by which the app knows it",
       [ids(turns(b, empty)), made["thread"]["preview"]], [[], ""])
since, _ = say(b, empty, "all new", "mine-5", [message("hello", "m5")])
s.check("an empty copy can be used at once, and the model hears nothing of the original",
        s.items(b, since, "agentMessage")[0]["text"] == "hello" and "first answer" not in str(s.asked()["input"]))

s.step("the whole of it, up to a turn, and turns that are not there")
copies = []
for more in ({}, {"lastTurnId": second}, {"beforeTurnId": NOBODY}, {"lastTurnId": NOBODY}, {"beforeTurnId": ""}):
    answer = b.ask("thread/fork", {"threadId": th, "excludeTurns": True, **more})
    copies.append("refused" if "error" in answer else ids(turns(b, answer["result"]["thread"]["id"])))
s.same("with no turn named the copy has the whole conversation", copies[0], [third, second, first])
s.same("`lastTurnId` names the last turn that is copied", copies[1], [second, first])
s.same("to copy up to a turn that is not there is refused, rather than all of it copied", copies[2:], ["refused"] * 3)

s.step("the server started again: a copy of a conversation nobody has open")
before = turns(b, copy)["data"]
server.kill(), server.wait()
_, path = s.server()
c = s.join("c", path)
made = c.result("thread/fork", {"threadId": copy, "beforeTurnId": own, "excludeTurns": True})
again = made["thread"]["id"]
s.same("a new server copies a conversation that nobody has opened there", ids(turns(c, again)), [second, first])
s.check("read back from the disk the turns of a copy are still the same, word for word",
        turns(c, again)["data"] == before[1:] == old["data"][1:])
since, _ = say(c, again, "and once more", "mine-6", [message("still here", "m6")])
s.same("a copy made by a new server goes on",
       [item["text"] for item in s.items(c, since, "agentMessage")], ["still here"])
s.end()
