"""Whatever is said or done has one id for good: live, read back, in a branch, and after a restart.

Relied on by crates/cm-chat/src/codex/conversation/history.rs, crates/cm-chat/src/codex/rows/mod.rs,
crates/cm-chat/src/codex/conversation/send.rs, apps/desktop/guest/codex/pictures.py
"""
from bed.events import call, message, patch, reasoning
from bed.scene import Scene

KINDS = ["userMessage", "reasoning", "commandExecution", "fileChange", "agentMessage"]


def ids(items):
    return [(i["type"], i["id"], i.get("clientId")) for i in items]


def back(client, thread):
    """The id of the last turn, and those of its items."""
    page = client.result("thread/turns/list", {"threadId": thread, "limit": 5, "itemsView": "full"})["data"]
    return page[0]["id"], ids(page[0]["items"])


s = Scene("item_ids", model="gpt-5.5")
a = s.app()
th = s.thread(a)
s.model.reply(reasoning("thinking", "rs1"), call("call-1", "exec_command", {"cmd": "echo hi"}))
s.model.reply(patch("call-2", "*** Begin Patch\n*** Add File: a.txt\n+one\n*** End Patch\n"))
s.model.reply(message("done", "msg-1"))
since, turn = s.say(a, th, "work", clientUserMessageId="mine-1")

live = ids(s.items(a, since))
s.same("each thing said or done is an item, in its order", [kind for kind, _, _ in live], KINDS)
s.same("a message has the key it was sent with", live[0][2], "mine-1")
s.same("an item ends under the id it began with", ids(s.items(a, since, method="item/started")), live)
s.same("read back, all of it is the same", back(a, th), (turn["id"], live))
branch = a.result("thread/fork", {"threadId": th})["thread"]
s.same("in a branch too", back(a, branch["id"]), (turn["id"], live))
a.end()
b = s.app("b")
b.result("thread/resume", {"threadId": th, "excludeTurns": True})
s.same("and after the server was started again", back(b, th), (turn["id"], live))
s.end()
