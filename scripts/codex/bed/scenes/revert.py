"""Going back and branching: every position, also while a turn runs, what is left of it, what the other client hears,
and what the model still knows. The app itself only branches; going back is what `codex` in the terminal does.

Relied on by crates/cm-daemon/src/chat/codex/ask.rs, crates/cm-chat/src/codex/conversation/link.rs,
crates/cm-chat/src/codex/conversation/history.rs
"""
import os

from bed.client import PATIENCE
from bed.events import call, message
from bed.scene import Scene

NOBODY = "01a2a25b-0000-7000-8000-000000000000"

s = Scene("revert", model="gpt-5.5")
_, path = s.server()
a, b = s.join("a", path), s.join("b", path)
th = s.thread(a)


def turns(thread=None, client=a):
    """What the user said in each turn that is left."""
    asked = {"threadId": thread or th, "limit": 20, "itemsView": "full", "sortDirection": "asc"}
    said = [[i["content"][0]["text"] for i in turn["items"] if i["type"] == "userMessage"]
            for turn in client.result("thread/turns/list", asked)["data"]]
    return [words[0] if words else "-" for words in said]


def told():
    """The user's words the model got last."""
    return [part["text"] for item in s.asked()["input"] if item.get("role") == "user" for part in item["content"]
            if part.get("type") == "input_text" and not part["text"].startswith("<")]


def talk(words, thread=None):
    s.model.reply(message(f"answer {words}", "m-" + words))
    _, turn = s.say(a, thread or th, words)
    return turn["id"]


def revert(before, left):
    """Goes back; `left` stays. Told to both, unless it is refused."""
    since = [(client, client.mark()) for client in (a, b)]
    answer = a.ask("thread/revert", {"threadId": th, "beforeTurnId": before})
    for client, mark in since:
        client.until("thread/reverted", mark, 0.5 if "error" in answer else PATIENCE)
    heard = [s.named(client, mark, "thread/reverted") for client, mark in since]
    s.same("the turns before the one named are left, or all of them where it is refused", turns(), left)
    if "error" in answer:
        s.same("nobody hears of a thread/revert that is refused", heard, [[], []])
    else:
        s.same("both clients hear that the conversation went back", heard, [[{"threadId": th}]] * 2)
    return "error" not in answer


def fork(**where):
    """A copy, as the answer tells of it, and its turns, or that it is refused."""
    answer = a.ask("thread/fork", {"threadId": th, **where})
    if "error" in answer:
        return None, "refused"
    made = answer["result"]["thread"]
    return made, turns(made["id"])


s.step("another client joins")
refusal = b.ask("thread/resume", {"threadId": th, "excludeTurns": True}).get("error") or {}
s.check("nobody can join a conversation before anything was said, in the words the app knows",
        "no rollout found" in refusal.get("message", ""))
one = talk("one")
s.check("another client can join after the first turn",
        "result" in b.ask("thread/resume", {"threadId": th, "excludeTurns": True}))
s.model.reply(call("c1", "exec_command", {"cmd": "echo kept > kept.txt"}))
two = talk("two")
s.model.clear()
three, four = talk("three"), talk("four")
s.same("the conversation has its four turns", turns(), ["one", "two", "three", "four"])

s.step("back to before the last one")
s.check("thread/revert is accepted for the last turn", revert(four, ["one", "two", "three"]))
s.same("read again the history is what thread/revert left", turns(), ["one", "two", "three"])

s.step("back to before one in the middle")
s.check("thread/revert is accepted for a turn in the middle", revert(two, ["one"]))
s.check("files made after that point stay", os.path.exists("kept.txt"))
talk("five")
s.same("the model no longer hears what was taken back", told(), ["one", "five"])

s.step("a turn that is already gone, and one that never was")
s.check("thread/revert is refused for a turn that is gone, and for one that never was",
        not revert(three, ["one", "five"]) and not revert(NOBODY, ["one", "five"]))

s.step("back to before the first one")
s.check("thread/revert is accepted for the first turn", revert(one, []))
six = talk("six")
s.same("back at the start the model hears nothing from before", told(), ["six"])

s.step("back while a turn runs")
s.model.reply(message(" ".join(["slow"] * 100), "m-slow"))
since, running = s.say(a, th, "seven", wait=False)
a.until("item/agentMessage/delta", since)
s.check("thread/revert is accepted while a turn runs",
        "result" in a.ask("thread/revert", {"threadId": th, "beforeTurnId": six}))
ended = a.until("turn/completed", since)
s.same("going back interrupts the turn that runs", ended and ended["params"]["turn"]["status"], "interrupted")
s.same("nothing is left of a turn that was taken back while it ran", turns(), [])
s.model.clear()

s.step("branching")
seven, eight = talk("seven again"), talk("eight")
mother = turns()
for words, where, wanted in (
        ("with no turn named the copy has all of it", {}, ["seven again", "eight"]),
        ("`lastTurnId` names the last turn a copy has", {"lastTurnId": seven}, ["seven again"]),
        ("a copy ends before `beforeTurnId`, here before the first one", {"beforeTurnId": seven}, []),
        ("`lastTurnId` with `beforeTurnId` is refused", {"lastTurnId": seven, "beforeTurnId": eight}, "refused"),
        ("to copy up to a turn that is not there is refused", {"lastTurnId": "nope"}, "refused")):
    bt = b.mark()
    made, left = fork(**where)
    s.same(words, left, wanted)
    if made:
        b.until("thread/started", bt)
        s.same("the other client hears of the copy",
               [params["thread"]["id"] for params in s.named(b, bt, "thread/started")], [made["id"]])
        branch = made["id"]
talk("nine", branch)
s.same("the model hears in a copy only what that has", told(), ["nine"])
s.same("a conversation that was copied is unchanged", turns(), mother)

s.step("a branch while a turn runs")
s.model.reply(message(" ".join(["slow"] * 60), "m-slow", pause=0.05))
since, running = s.say(a, th, "ten", wait=False)
a.until("item/agentMessage/delta", since)
made, left = fork()
s.same("a copy of the whole has the turn that runs", left, ["seven again", "eight", "ten"])
s.same("in the copy the turn that runs is an interrupted one without an end",
       [made["turns"][-1][field] for field in ("status", "completedAt")], ["interrupted", None])
fork(lastTurnId=running)
s.same("a copy can end before the turn that runs", fork(beforeTurnId=running)[1], ["seven again", "eight"])
ended = a.until("turn/completed", since)
s.same("a turn goes on to its end though its conversation was copied",
       ended and ended["params"]["turn"]["status"], "completed")

s.step("after a restart")
b.end(), a.end()
s.programs[-1].terminate(), s.programs[-1].wait()
_, path = s.server()
a = s.join("c", path)
s.same("after a restart what was taken back is still gone", turns(client=a), ["seven again", "eight", "ten"])
s.end()
