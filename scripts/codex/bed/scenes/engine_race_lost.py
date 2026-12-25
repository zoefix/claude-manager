"""A stop sent in one breath with turn/start: whether the server still keeps the user's message is a matter of luck, and
the model may hear later even of one that the history does not have. Repeated until each of the endings was seen; how
many tries that takes differs from run to run.

Relied on by crates/cm-chat/src/codex/conversation/steer.rs, crates/cm-chat/src/codex/conversation/stop.rs
"""
# alone: it keeps one processor busy on purpose
import os
import subprocess
import time

from bed.events import message
from bed.scene import Scene

KEPT = "turn/started came, the message was kept"
DROPPED = "turn/started came, the message was dropped"
NOTHING = "not even turn/started came, the message was dropped"

s = Scene("engine_race_lost", model="gpt-5.5")
everywhere = os.sched_getaffinity(0)
os.sched_setaffinity(0, {min(everywhere)})  # a server with one processor, and a busy one, drops more of them
_, path = s.server()
busy = [subprocess.Popen(["python3", "-c", "while True: pass"]) for _ in range(3)]
os.sched_setaffinity(0, everywhere)
a = s.join("a", path)
th = s.thread(a)
s.model.reply(message("hello", "m0"))
s.say(a, th, "hello", clientUserMessageId="mine-0")


def post(method, params):
    a.count += 1
    a.send({"id": a.count, "method": method, "params": params})
    return a.count


def answer(number):
    a.wait(lambda: number in a.answers)
    got = a.answers.pop(number, {})
    return got.get("error") or got.get("result")


def once(n):
    """One message with its stop. Which of the endings it had."""
    since, asked = a.mark(), len(s.model.asked)
    words = [{"type": "text", "text": f"message {n}."}]
    first = post("turn/start", {"threadId": th, "clientUserMessageId": f"mine-{n}", "input": words})
    second = post("turn/interrupt", {"threadId": th, "turnId": ""})
    turn, stop = answer(first)["turn"]["id"], answer(second)
    ended = a.until("turn/completed", since, where=lambda p: p["turn"]["id"] == turn)
    time.sleep(0.05)
    last = a.result("thread/turns/list", {"threadId": th, "limit": 1, "itemsView": "full"})["data"][0]
    began = bool(s.named(a, since, "turn/started"))
    heard = [item["clientId"] for item in s.items(a, since, "userMessage", "item/started")]
    facts = {
        "the stop is accepted": stop == {},
        "the turn is interrupted": ended and ended["params"]["turn"]["status"] == "interrupted",
        "it is so in the history": (last["id"], last["status"]) == (turn, "interrupted"),
        "the history has the message where an event told of it, and only there":
            heard == [item.get("clientId") for item in last["items"]] and heard in ([], [f"mine-{n}"]),
        "no event tells of the message before turn/started": began or not heard,
        "the model is not asked": len(s.model.asked) == asked,
    }
    wrong.update(words for words, fine in facts.items() if not fine)
    return KEPT if heard else DROPPED if began else NOTHING


s.step("turn/start and turn/interrupt with an empty id, one right behind the other")
wrong, endings, n, last, until = set(), {}, 0, 0, time.monotonic() + 20
while len(set(endings.values())) < 3 and time.monotonic() < until:
    n += 1
    ending = once(n)
    if ending not in endings.values():
        s.model.reply(message("yes", f"m{n}"))
        s.say(a, th, "Did you get that?", clientUserMessageId=f"after-{n}")
        last = n
    endings[n] = ending
for program in busy:
    program.kill()
told = str([body["input"] for body in s.model.asked])
heard = {ending: [f"message {at}." in told for at in endings if at <= last and endings[at] == ending]
         for ending in (KEPT, DROPPED, NOTHING)}
s.same("whatever comes first, these hold: the stop is accepted, the turn interrupted, in the history too, the model "
       "not asked, and the history has the message just where an event told of it", sorted(wrong), [])
s.check("the model hears later of every message that was kept", all(heard[KEPT]))
s.show(f"in {n} tries, by luck: how often it came to that, and how often the model heard of the message",
       {ending: [len(each), sum(each)] for ending, each in heard.items()})
s.end()
