"""Deleting and archiving: which conversations can go, who hears of it, and what becomes of their branches.

Relied on by crates/cm-daemon/src/codex/removal.rs, crates/cm-daemon/src/codex/threads.rs,
crates/cm-chat/src/codex/ending.rs, apps/desktop/guest/codex/pictures.py
"""
import os

from bed.events import call, message
from bed.model import thread_of
from bed.scene import CODEX_HOME, Scene

NEEDED = "others need it"
s = Scene("deleting", model="gpt-5.5")


def talk(client, name, *words, thread=None):
    """A conversation whose every word starts with its name."""
    thread = thread or s.thread(client)
    turns = []
    for word in words:
        s.model.reply(message(f"{name}answer to {word}", f"m-{name}-{word}"))
        turns.append(s.say(client, thread, f"{name}said {word}")[1]["id"])
    return thread, turns


def branch(client, mother, last):
    return client.result("thread/fork", {"threadId": mother, "excludeTurns": True, "lastTurnId": last})["thread"]["id"]


def records(thread):
    """The folders its records are in."""
    return [os.path.relpath(root, CODEX_HOME).split("/")[0] for root, _, files in os.walk(CODEX_HOME)
            for file in files if file.startswith("rollout-") and thread in file]


def do(client, method, thread):
    """`told` once everybody is, or why it was refused, by the words that the app knows."""
    since = client.mark()
    error = client.ask(method, {"threadId": thread}).get("error")
    if error:
        return NEEDED if "forked history still references it" in error["message"] else error["message"]
    return "told" if client.until(method + "d", since, where=lambda p: p["threadId"] == thread) else "not told"


def look(client, *threads):
    """Of each: whether it is in the list, the words it shows, and those the model hears next."""
    listed = [t["id"] for t in client.result("thread/list", {"limit": 50})["data"]]
    found = []
    for thread in threads:
        error = client.ask("thread/resume", {"threadId": thread, "excludeTurns": True}).get("error")
        if error:
            found.append((thread in listed, error["message"].replace(thread, "ID")))
            continue
        turns = client.result("thread/turns/list", {
            "threadId": thread, "limit": 20, "itemsView": "full", "sortDirection": "asc"})
        shown = [i["content"][0]["text"] for t in turns["data"] for i in t["items"] if i["type"] == "userMessage"]
        s.model.reply(message("still here", "m-x"))
        s.say(client, thread, "go on")
        parts = [p["text"] for i in s.asked()["input"] if i.get("role") == "user" for p in i["content"]]
        found.append((thread in listed, shown, [text for text in parts if not text.startswith("<")]))
    return found


def as_said(*words):
    """What `look` finds of one that is as it was."""
    return True, list(words), [*words, "go on"]


s.step("the mother of a branch is deleted")
a = s.app("a")
A, turns = talk(a, "A", "one", "two", "three")
B = branch(a, A, turns[1])
talk(a, "B", "four", thread=B)
s.same("it is refused as long as the branch is there", do(a, "thread/delete", A), NEEDED)
a.end()
a = s.app("a2")
s.same("after a restart too, before anything was opened", do(a, "thread/delete", A), NEEDED)
s.same("nothing is lost by that", look(a, A, B), [as_said("Asaid one", "Asaid two", "Asaid three"),
                                                  as_said("Asaid one", "Asaid two", "Bsaid four")])

s.step("first the branch, then the mother")
s.same("the branch can go", do(a, "thread/delete", B), "told")
s.same("then the mother too", do(a, "thread/delete", A), "told")
s.same("neither leaves a record", records(A) + records(B), [])
a.end()

s.step("the mother is archived")
a = s.app("a3")
C, turns = talk(a, "C", "one", "two", "three")
D = branch(a, C, turns[1])
talk(a, "D", "four", thread=D)
s.same("a mother can be archived", do(a, "thread/archive", C), "told")
s.same("her record is in the archive's folder then", records(C), ["archived_sessions"])
a.end()
a = s.app("a4")
s.same("she is in the list of the archived",
       [t["id"] for t in a.result("thread/list", {"limit": 9, "archived": True})["data"]], [C])
found = look(a, D, C)
s.same("the branch goes on with her words", found[0], as_said("Csaid one", "Csaid two", "Dsaid four"))
s.check(f"she is off the list, and does not open since she is archived: {found[1]}",
        not found[1][0] and found[1][1].startswith("session ID is archived"))
s.same("she cannot be deleted from there either", do(a, "thread/delete", C), NEEDED)
s.same("she can be had back", do(a, "thread/unarchive", C), "told")
s.same("as she was", look(a, C), [as_said("Csaid one", "Csaid two", "Csaid three")])

s.step("a conversation that went back is deleted")
E, turns = talk(a, "E", "one", "two", "three")
a.result("thread/revert", {"threadId": E, "beforeTurnId": turns[1]})
talk(a, "E", "four", thread=E)
a.result("thread/name/set", {"threadId": E, "name": "Ename"})
s.same("it can be deleted", do(a, "thread/delete", E), "told")
s.same("with the records from before and after", records(E), [])
a.end()
a = s.app("a5")
s.check("it does not come back after a restart",
        E not in [t["id"] for t in a.result("thread/list", {"limit": 50})["data"]])
a.end()
a = s.app("a6")
s.same("the others are as they were", look(a, C), [as_said("Csaid one", "Csaid two", "Csaid three", "go on")])
a.end()

s.step("one with a sub-agent is deleted")
a = s.app("a7")
F = s.thread(a, model="gpt-6.2-sol")
s.model.reply(call("s1", "spawn_agent", {"task_name": "helper", "message": "run it", "fork_turns": "none"},
                   namespace="collaboration"), when=lambda body: thread_of(body) == F)
s.model.reply(message("Hanswer", "m1"), when=lambda body: thread_of(body) != F)
s.model.reply(call("s2", "wait_agent", {"timeout_ms": 10000}, namespace="collaboration"),
              when=lambda body: thread_of(body) == F)
s.model.reply(message("Fanswer", "m2"), when=lambda body: thread_of(body) == F)
since, _ = s.say(a, F, "Fsaid use a helper")
helper = s.items(a, since, "subAgentActivity")[0]["agentThreadId"]
s.model.clear()
s.same("the sub-agent has a record of its own", records(helper), ["sessions"])
s.same("the conversation can be deleted", do(a, "thread/delete", F), "told")
gone = {p["threadId"] for p in s.named(a, since, "thread/deleted")}
s.same("the sub-agent goes with it", (records(F) + records(helper), gone), ([], {F, helper}))

s.step("one that is still at work is deleted")
G = s.thread(a)
s.model.reply(message(" ".join(["Ganswer"] * 200), "m3", pause=0.02))
since, _ = s.say(a, G, "Gsaid go", wait=False)
a.until("item/agentMessage/delta", since)
s.same("it can be deleted", do(a, "thread/delete", G), "told")
s.same("its turn is stopped", [p["turn"]["status"] for p in s.named(a, since, "turn/completed")], ["interrupted"])
s.same("its record is gone", records(G), [])
a.end()
s.end()
