"""Words for a turn that runs: read at its next step, in the order they came, also during its last words; and what
takes none in.

Relied on by crates/cm-chat/src/codex/conversation/steer.rs, crates/cm-chat/src/codex/conversation/send.rs,
crates/cm-chat/src/codex/ending.rs
"""
import json

from bed.events import call, message
from bed.scene import Scene

FOUND = json.dumps({"findings": [], "overall_correctness": "patch is correct", "overall_explanation": "Nothing to say.",
                    "overall_confidence_score": 0.9})

# A command that goes on until we let it end.
WAITS = "until [ -e go ]; do sleep 0.1; done; rm go"
s = Scene("telling", model="gpt-5.5")
a = s.app()
th = s.thread(a)


def tell(turn, key, words):
    """As the app does it: into the turn it means, under a name of its own."""
    given = {"input": [{"type": "text", "text": words}], "clientUserMessageId": key}
    return a.ask("turn/steer", {"threadId": th, "expectedTurnId": turn, **given})


def order(since):
    """The messages by the names we gave them, and what the model did."""
    return [i.get("clientId") or i["id"] for i in s.items(a, since)
            if i["type"] in ("userMessage", "agentMessage", "commandExecution")]


def heard():
    parts = [p.get("text", "") for i in s.asked()["input"] if i.get("role") == "user" for p in i["content"]]
    return [words for words in parts if words.startswith("Told")]


def turns_ended(since):
    return [p["turn"]["status"] for p in s.named(a, since, "turn/completed")]


def refused_by(answer):
    """The kind of turn that takes nothing in, as the app reads it."""
    info = ((answer.get("error") or {}).get("data") or {}).get("codexErrorInfo") or {}
    return (info.get("activeTurnNotSteerable") or {}).get("turnKind")


s.step("while a command runs")
s.model.reply(call("c1", "exec_command", {"cmd": f"{WAITS}; echo one", "yield_time_ms": 30000}))
s.model.reply(message("Both read. The tests come next.", "m1"))
since, turn = s.say(a, th, "Fix the login", wait=False, clientUserMessageId="said-1")
a.until("item/started", since, where=lambda p: p["item"]["type"] == "commandExecution")
taken = [tell(turn, "told-1", "Told: the tests too"), tell(turn, "told-2", "Told: and no new files")]
open("go", "w").close()
s.same("both are taken into that turn", [answer.get("result") for answer in taken], [{"turnId": turn}] * 2)
a.until("turn/completed", since)
s.same("each is read once the command is over, under its own name and in the order they came", order(since),
       ["said-1", "c1", "told-1", "told-2", "m1"])
s.same("the model has both", heard(), ["Told: the tests too", "Told: and no new files"])
s.same("it is one turn", turns_ended(since), ["completed"])

s.step("during its last words")
s.model.reply(message(" ".join(["word"] * 60), "m2", pause=0.02))
s.model.reply(message("Then that as well.", "m3"))
since, turn = s.say(a, th, "What did you change?", wait=False, clientUserMessageId="said-2")
a.until("item/agentMessage/delta", since)
s.same("it is taken there too", tell(turn, "told-3", "Told: only the names").get("result"), {"turnId": turn})
a.until("turn/completed", since)
s.same("and the same turn answers it", (order(since)[-2:], turns_ended(since)), (["told-3", "m3"], ["completed"]))

s.step("while it compacts")
s.model.reply(message(" ".join(["summary"] * 60), "s1", pause=0.02))
since = a.mark()
a.ask("thread/compact/start", {"threadId": th})
begun = a.until("turn/started", since)["params"]["turn"]["id"]
s.same("a compaction takes nothing in, and says so", refused_by(tell(begun, "told-4", "Told: after that")), "compact")
a.until("turn/completed", since)
s.model.reply(message("Read now.", "m4"))
_, ended = s.say(a, th, "Told: after that", clientUserMessageId="told-4")
s.same("under the same name it begins a turn once that is over", ended and ended["status"], "completed")

s.step("during a review")
s.model.reply(call("r1", "exec_command", {"cmd": f"{WAITS}; git status --short", "yield_time_ms": 30000}))
s.model.reply(message(FOUND, "r2"))
since = a.mark()
turn = a.ask("review/start", {"threadId": th, "target": {"type": "uncommittedChanges"}})["result"]["turn"]["id"]
a.until("item/started", since, where=lambda p: p["item"]["type"] == "commandExecution")
s.same("nor does a review", refused_by(tell(turn, "told-5", "Told: the tests as well")), "review")
open("go", "w").close()
a.until("turn/completed", since)
s.model.reply(message("Read now, too.", "m5"))
s.say(a, th, "Told: the tests as well", clientUserMessageId="told-5")

s.step("with the turn over")
s.check("there is no turn to tell", "error" in tell(turn, "told-6", "Told: too late"))
s.end()
