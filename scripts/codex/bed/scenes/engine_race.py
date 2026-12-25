"""Stopping, sending and steering at the very moment something else happens: which of the two comes first, what the
history keeps of it, and by which words the server refuses.

Relied on by crates/cm-chat/src/codex/conversation/stop.rs, crates/cm-chat/src/codex/conversation/send.rs,
crates/cm-chat/src/codex/conversation/steer.rs, crates/cm-chat/src/codex/ending.rs
"""
import os
import time

from bed.events import call, message
from bed.scene import Scene

s = Scene("engine_race", model="gpt-5.5")
NOBODY = "01a00000-0000-7000-8000-000000000000"
server, path = s.server()
a = s.join("a", path)


def post(method, params):
    """Sends a request and does not wait for its answer."""
    a.count += 1
    a.send({"id": a.count, "method": method, "params": params})
    return a.count


def answer(number):
    """The error or the result a request got."""
    a.wait(lambda: number in a.answers)
    got = a.answers.pop(number, {})
    return got.get("error") or got.get("result")


def ask(method, params):
    return answer(post(method, params))


def refusal(words, method, params):
    """The app knows a refusal by these words: they, where they are in it, else all that it says."""
    said = ask(method, params).get("message", "no refusal at all")
    return words if words in said else said


def start(th, words, mine):
    return {"threadId": th, "clientUserMessageId": mine, "input": [{"type": "text", "text": words}]}


def slow(item_id, count=50):
    return message(" ".join(f"w{i}" for i in range(count)), item_id, pause=0.03)


def held(seconds):
    """The answer is whole, but the turn is not over yet: the model's stream stays open."""
    return [(seconds, {"type": "response.in_progress", "response": {"id": "held"}})]


def over(since, turn):
    ended = a.until("turn/completed", since, where=lambda p: p["turn"]["id"] == turn)
    time.sleep(0.3)
    return ended and ended["params"]["turn"]["status"]


def kept(th):
    """The turns as history has them."""
    asked = {"threadId": th, "limit": 50, "itemsView": "full", "sortDirection": "asc"}
    page = a.result("thread/turns/list", asked)["data"]
    return [(t["status"], [i.get("clientId") or i.get("text") or i["type"] for i in t["items"]]) for t in page]


def messages(since):
    """The user's messages that were heard of, by the names we gave them."""
    return [item["clientId"] for item in s.items(a, since, "userMessage")]


def left_open(since):
    """Items that began and never ended."""
    ended = [item["id"] for item in s.items(a, since)]
    return [item["id"] for item in s.items(a, since, method="item/started") if item["id"] not in ended]


s.step("stopped after turn/start was answered and before turn/started came: with the id in the answer")
th = s.thread(a)
s.model.reply(message("I went on", "m1"))
since = a.mark()
turn = ask("turn/start", start(th, "one", "mine-1"))["turn"]["id"]
got = [refusal("no active turn", "turn/interrupt", {"threadId": th, "turnId": turn}), over(since, turn)]
s.check("a stop before turn/started is refused in the words the app knows and the turn goes on, or else it ends that",
        got in (["no active turn", "completed"], ["no refusal at all", "interrupted"]))
s.model.clear()
s.model.reply(slow("m2"))
since = a.mark()
turn = ask("turn/start", start(th, "two", "mine-2"))["turn"]["id"]
early = refusal("no active turn", "turn/interrupt", {"threadId": th, "turnId": turn})
heard = a.until("item/started", since, where=lambda p: p["item"].get("clientId") == "mine-2")
late = refusal("no active turn", "turn/interrupt", {"threadId": th, "turnId": turn})
s.same("once the message was heard a stop is accepted, unless the one before turn/started was",
       late, "no refusal at all" if early == "no active turn" else "no active turn")
s.same("a turn stopped like that is interrupted, and its message stays in the history if it was heard",
       [over(since, turn), kept(th)[-1]], ["interrupted", ("interrupted", ["mine-2"] if heard else [])])
s.model.clear()

s.step("an empty id while the answer comes, and when nothing runs (before turn/start is answered: engine_race_lost)")
th = s.thread(a)
s.model.reply(slow("m4"))
since, turn = a.mark(), ask("turn/start", start(th, "four", "mine-4"))["turn"]["id"]
a.until("item/agentMessage/delta", since)
s.same("a stop without an id is accepted", ask("turn/interrupt", {"threadId": th, "turnId": ""}), {})
s.same("a stop without an id ends the turn that runs", over(since, turn), "interrupted")
s.same("what a stopped turn was saying gets no item/completed, and is not in the history",
       [left_open(since), kept(th)[-1]],
       [["m4"], ("interrupted", ["mine-4"])])
s.model.clear()
s.same("a stop without an id is accepted when nothing runs, too",
       ask("turn/interrupt", {"threadId": th, "turnId": ""}), {})

s.step("a stop and the next message in one breath")
th = s.thread(a)
s.model.reply(slow("m5"))
s.model.reply(message("the new answer", "m6"))
since, turn = a.mark(), ask("turn/start", start(th, "five", "mine-5"))["turn"]["id"]
a.until("item/agentMessage/delta", since)
first, second = post("turn/interrupt", {"threadId": th, "turnId": turn}), post("turn/start", start(th, "six", "mine-6"))
s.same("a stop with a message right behind it is accepted", answer(first), {})
new = answer(second)["turn"]["id"]
s.same("a message right behind a stop opens a turn of its own", [new != turn, over(since, new)], [True, "completed"])
heard = [(n["method"], n["params"]["turn"]["id"]) for n in a.notes[since:] if n["method"].startswith("turn/")]
s.same("the turn of a message right behind a stop begins once the stopped one is over", heard,
       [("turn/started", turn), ("turn/completed", turn), ("turn/started", new), ("turn/completed", new)])
s.same("each of the two turns has its message in the history", kept(th),
       [("interrupted", ["mine-5"]), ("completed", ["mine-6", "the new answer"])])
s.model.clear()

s.step("two turn/start: the second while the first still speaks")
th = s.thread(a)
s.model.reply(slow("m7"))
s.model.reply(message("the answer to both", "m8"))
since, turn = a.mark(), ask("turn/start", start(th, "seven", "mine-7"))["turn"]["id"]
a.until("item/agentMessage/delta", since)
s.same("turn/start while a turn runs is answered with that turn",
       ask("turn/start", start(th, "eight", "mine-8"))["turn"]["id"], turn)
over(since, turn)
s.same("the turn that runs then has both messages", [len(s.named(a, since, "turn/started")), messages(since)],
       [1, ["mine-7", "mine-8"]])
s.same("what the model was saying is cut off, and the history has only the answer to both",
       [left_open(since), kept(th)],
       [["m7"], [("completed", ["mine-7", "mine-8", "the answer to both"])]])
s.model.clear()

s.step("two turn/start in one breath")
th = s.thread(a)
s.model.reply(slow("m9"))
s.model.reply(message("the answer to both", "m10"))
since = a.mark()
first, second = post("turn/start", start(th, "nine", "mine-9")), post("turn/start", start(th, "ten", "mine-10"))
turn = answer(first)["turn"]["id"]
s.same("two turn/start in one breath are answered with the same turn", answer(second)["turn"]["id"], turn)
over(since, turn)
s.same("the turn of two turn/start in one breath has both messages, in the order they were sent",
       messages(since), ["mine-9", "mine-10"])
s.model.clear()

s.step("turn/steer while it speaks, and the ids that do not fit")
th = s.thread(a)
s.model.reply(message("done", "m11"))
since, turn = a.mark(), ask("turn/start", start(th, "eleven", "mine-11"))["turn"]["id"]
over(since, turn)
before = turn
s.model.reply(slow("m12"))
s.model.reply(message("I heard you", "m13"))
since, turn = a.mark(), ask("turn/start", start(th, "twelve", "mine-12"))["turn"]["id"]
a.until("item/agentMessage/delta", since)
refused = [ask("turn/steer", {"expectedTurnId": before, **start(th, "x", "never-1")}),
           ask("turn/steer", {"expectedTurnId": "", **start(th, "x", "never-2")})]
s.check("turn/steer for another turn, or for none, is refused", all("message" in got for got in refused))
s.same("a stop of another turn is refused in the words the app knows",
       refusal("expected active turn", "turn/interrupt", {"threadId": th, "turnId": before}), "expected active turn")
s.same("turn/steer for the turn that runs is accepted",
       ask("turn/steer", {"expectedTurnId": turn, **start(th, "in between", "mine-13")}), {"turnId": turn})
over(since, turn)
s.same("what the model was saying is cut off by turn/steer, and it answers in the same turn",
       [left_open(since), kept(th)[-1]], [["m12"], ("completed", ["mine-12", "mine-13", "I heard you"])])
s.model.clear()

s.step("the answer is whole, the turn not over yet")
s.model.reply(message("whole", "m14"), held(1))
s.model.reply(message("one thing more", "m15"))
since, turn = a.mark(), ask("turn/start", start(th, "fourteen", "mine-14"))["turn"]["id"]
a.until("item/completed", since, where=lambda p: p["item"]["id"] == "m14")
ask("turn/steer", {"expectedTurnId": turn, **start(th, "wait", "mine-15")})
s.same("a message between the answer and the end of the turn has that turn go on",
       [over(since, turn), [item["id"] for item in s.items(a, since, "agentMessage")]], ["completed", ["m14", "m15"]])
s.model.reply(message("whole again", "m16"), held(1))
since, turn = a.mark(), ask("turn/start", start(th, "sixteen", "mine-16"))["turn"]["id"]
a.until("item/completed", since, where=lambda p: p["item"]["id"] == "m16")
ask("turn/interrupt", {"threadId": th, "turnId": turn})
s.same("a turn stopped after its answer counts as interrupted, with the answer whole",
       [over(since, turn), kept(th)[-1]],
       ["interrupted", ("interrupted", ["mine-16", "whole again"])])
s.model.clear()

s.step("the turn is over this very moment")
s.model.reply(message("over", "m17"))
since, turn = a.mark(), ask("turn/start", start(th, "seventeen", "mine-17"))["turn"]["id"]
a.until("turn/completed", since, where=lambda p: p["turn"]["id"] == turn)
s.check("turn/steer for a turn that is over is refused",
        "message" in ask("turn/steer", {"expectedTurnId": turn, **start(th, "too late", "never-3")}))
s.same("a stop of a turn that is over is refused in the words the app knows",
       refusal("no active turn", "turn/interrupt", {"threadId": th, "turnId": turn}), "no active turn")
s.model.reply(message("a new one", "m18"))
since = a.mark()
new = ask("turn/start", start(th, "eighteen", "mine-18"))["turn"]["id"]
s.same("turn/start right after the end of a turn simply opens the next one",
       [new != turn, over(since, new)], [True, "completed"])

s.step("a message put in while a command runs, then a stop before the model read it")
s.model.reply(call("c1", "exec_command", {"cmd": "sleep 30.5", "yield_time_ms": 20000}))
since, turn = a.mark(), ask("turn/start", start(th, "nineteen", "mine-19"))["turn"]["id"]
a.until("item/started", since, where=lambda p: p["item"]["type"] == "commandExecution")
s.same("a message is accepted while a command runs",
       ask("turn/steer", {"expectedTurnId": turn, **start(th, "put in", "lost-1")}), {"turnId": turn})
ask("turn/interrupt", {"threadId": th, "turnId": turn})
s.same("a stop before the model read that message interrupts the turn", over(since, turn), "interrupted")
s.check("no event ever tells of a message the model did not read, and it is not in the history",
        "lost-1" not in str(a.notes[since:]) and "lost-1" not in str(kept(th)))
ask("thread/backgroundTerminals/clean", {"threadId": th})
s.model.reply(message("what was it", "m19"))
since, turn = a.mark(), ask("turn/start", start(th, "twenty", "mine-20"))["turn"]["id"]
over(since, turn)
told = str(s.asked()["input"])
s.check("the model does not hear such a message afterwards", "nineteen" in told and "put in" not in told)

s.step("a command that is over already")
s.model.reply(call("c2", "exec_command", {"cmd": "echo hi"}))
s.model.reply(message("said hi", "m20"))
since, turn = a.mark(), ask("turn/start", start(th, "twenty-one", "mine-21"))["turn"]["id"]
over(since, turn)
process = next(i["processId"] for i in s.items(a, since, "commandExecution") if i["id"] == "c2")
ended = [ask("thread/backgroundTerminals/terminate", {"threadId": th, "processId": each})
         for each in (process, "1", "c2")]
s.same("to end a command that is over, or one that never was, is no error, but the answer says so", ended[:2],
       [{"terminated": False}] * 2)

s.step("a conversation that is not there")
words = {"input": [{"type": "text", "text": "x"}]}
said = {method: ask(method, {"threadId": NOBODY, **more}) for method, more in (
    ("turn/start", words), ("turn/interrupt", {"turnId": NOBODY}), ("turn/steer", {"expectedTurnId": NOBODY, **words}),
    ("thread/resume", {"excludeTurns": True}), ("thread/fork", {"excludeTurns": True}), ("thread/turns/list", {}),
    ("thread/backgroundTerminals/list", {}), ("thread/unsubscribe", {}))}
s.same("to take up or copy a conversation that is not there is refused in the words the app knows",
       [said[method].get("message") for method in ("thread/resume", "thread/fork")],
       [f"no rollout found for thread id {NOBODY}"] * 2)
s.same("to read a conversation that is not there is refused too, in the words the app knows",
       said["thread/turns/list"].get("message"), f"thread not loaded: {NOBODY}")
s.check("whatever else is done to one that is not there is refused", all("message" in said[method] for method in (
    "turn/start", "turn/interrupt", "turn/steer", "thread/backgroundTerminals/list")))
s.check("to let go of one that is not there is not refused", "status" in said["thread/unsubscribe"])
s.check("a name that is no id is refused", "message" in ask("turn/start", start("standin-1", "x", "never-4")))

s.step("the server started again, and the conversation was not taken up yet")
os.makedirs("/etc/codex", exist_ok=True)
with open("/etc/codex/requirements.toml", "w", encoding="utf-8") as file:  # for the last step
    file.write('[[hooks.UserPromptSubmit]]\n[[hooks.UserPromptSubmit.hooks]]\ntype = "command"\ncommand = "sleep 1"\n')
server.kill(), server.wait()
_, path = s.server()
a = s.join("b", path)
s.check("nobody can say anything in a conversation that the new server has not opened",
        "message" in ask("turn/start", start(th, "too early", "never-5")))
ask("thread/resume", {"threadId": th, "excludeTurns": True})

s.step("stopped after turn/started and before the message was written down (otherwise luck: engine_race_lost)")
since, before = a.mark(), len(s.model.asked)
turn = ask("turn/start", start(th, "swallowed", "lost-2"))["turn"]["id"]
a.until("hook/started", since)
ask("turn/interrupt", {"threadId": th, "turnId": turn})
s.same("a turn stopped before its message was written down is interrupted, and the model not asked",
       [over(since, turn), len(s.model.asked)],
       ["interrupted", before])
s.same("a turn stopped that early is in the history without its message, of which no event told",
       [kept(th)[-1], messages(since)], [("interrupted", []), []])
s.model.reply(message("say it again", "m21"))
since, turn = a.mark(), ask("turn/start", start(th, "twenty-two", "mine-22"))["turn"]["id"]
over(since, turn)
s.check("the model never hears the message of a turn stopped that early", "swallowed" not in str(s.asked()["input"]))
s.end()
