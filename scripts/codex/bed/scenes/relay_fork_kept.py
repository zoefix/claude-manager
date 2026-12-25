"""Through our relay: a copy of a conversation is kept before anything is said in it, a new conversation is not.

Relied on by crates/cm-daemon/src/chat/codex/ask.rs, crates/cm-chat/src/codex/conversation/link.rs,
crates/cm-daemon/src/codex/threads.rs
"""
from bed.events import message
from bed.relay import project, relay
from bed.scene import Scene

GONE = "no rollout found"  # the words the app knows it by

s = Scene("relay_fork_kept", model="gpt-5.5")
server, _ = s.server()
folder = project("copied")
a = relay(s, "a", folder)
th = s.thread(a, cwd=folder)
s.model.reply(message("one", "m1"))
s.say(a, th, "first")


def is_gone(answer):
    return GONE in (answer.get("error") or {}).get("message", "")


s.step("a copy and a new one, with nothing said in either")
copy = a.result("thread/fork", {"threadId": th, "cwd": folder})["thread"]
s.same("the copy stands still and is there to stay", [copy["status"], copy["ephemeral"]], [{"type": "idle"}, False])
s.same("a copy has what was said until then, and its preview tells that it is not empty",
       [[turn["status"] for turn in copy["turns"]], copy["preview"]], [["completed"], "first"])
blank = s.thread(a, cwd=folder)
s.same("whoever made a copy can let go of it", a.result("thread/unsubscribe", {"threadId": copy["id"]}),
       {"status": "unsubscribed"})
b = relay(s, "b", folder)
taken, refused = [b.ask("thread/resume", {"threadId": each, "excludeTurns": True}) for each in (copy["id"], blank)]
s.check("somebody else can take the copy up", "result" in taken)
s.check("a conversation nobody spoke in cannot be taken up, in the words the app knows", is_gone(refused))
a.end()
b.end()

s.step("after the server started again")
server.kill(), server.wait()
s.server()
c = relay(s, "c", folder)
kept, gone, original = [c.ask("thread/resume", {"threadId": each}) for each in (copy["id"], blank, th)]
s.same("after a restart the copy and the original are there, with what was said",
       [[turn["status"] for turn in each["result"]["thread"]["turns"]] for each in (kept, original)],
       [["completed"], ["completed"]])
s.check("after a restart the conversation nobody spoke in is gone, in the same words", is_gone(gone))
listed = [thread["id"] for thread in c.result("thread/list", {"limit": 20})["data"]]
s.same("the list has the copy and the original, and nothing else", sorted(listed), sorted([copy["id"], th]))
s.end()
