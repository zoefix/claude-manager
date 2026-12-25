"""Compaction and review: how they come, what is said to words sent into them, and how the history has them.

Relied on by crates/cm-chat/src/codex/past/whole.rs, crates/cm-chat/src/codex/ending.rs,
crates/cm-chat/src/codex/conversation/threads.rs, crates/cm-chat/src/codex/rows/said.rs
"""
import json
import os
import subprocess

from bed.events import call, message
from bed.scene import Scene

s = Scene("compact_review", model="gpt-5.5")
a = s.app()
th = s.thread(a)
s.model.reply(message("hello", "m0"))
s.say(a, th, "hi")


def kinds(turn):
    return [i["type"] for i in turn["items"]]


def takes_nothing(error):
    """Whether an error of `turn/steer` or `turn/start` says, as the app reads it, that the turn takes no words."""
    info = (error.get("data") or {}).get("codexErrorInfo") or {}
    return "activeTurnNotSteerable" in info or "ActiveTurnNotSteerable" in error["message"]


s.step("thread/compact/start")
s.model.reply(message("Summary: we said hello.", "c1"))
since = a.mark()
a.result("thread/compact/start", {"threadId": th})
ended = a.until("turn/completed", since)["params"]["turn"]
told = [(n["method"], n["params"]["item"]["type"]) for n in a.notes[since:] if n["method"].startswith("item/")]
s.same("a compaction is a turn with one item, which begins and ends", (ended["status"], told),
       ("completed", [("item/started", "contextCompaction"), ("item/completed", "contextCompaction")]))

s.step("words while it compacts")
s.model.reply(message(" ".join(["summary"] * 60), "c2", pause=0.02))
s.model.reply(message("I heard you", "m1"))
since = a.mark()
a.ask("thread/compact/start", {"threadId": th})
begun = a.until("turn/started", since)["params"]["turn"]["id"]
steer = {"threadId": th, "expectedTurnId": begun, "input": [{"type": "text", "text": "steered"}]}
error = a.ask("turn/steer", steer)["error"]
s.check("words for the turn are refused, and the error says why", takes_nothing(error))
error = a.ask("turn/start", {"threadId": th, "input": [{"type": "text", "text": "started"}]})["error"]
s.check("so is a new turn", takes_nothing(error))
a.ask("thread/compact/start", {"threadId": th})
a.until("turn/completed", since)
a.until("turn/completed", since, where=lambda p: p["turn"]["id"] != begun)
s.model.clear()

s.step("compaction stopped by the user")
s.model.reply(message(" ".join(["summary"] * 100), "c3", pause=0.02))
since = a.mark()
a.ask("thread/compact/start", {"threadId": th})
begun = a.until("turn/started", since)["params"]["turn"]["id"]
a.result("turn/interrupt", {"threadId": th, "turnId": begun})
s.same("a compaction can be stopped", a.until("turn/completed", since)["params"]["turn"]["status"], "interrupted")
s.model.clear()

s.step("review/start")
for words in (["init", "-q"], ["config", "user.email", "lab"], ["config", "user.name", "lab"],
              ["commit", "-q", "--allow-empty", "-m", "first"]):
    subprocess.run(["git", *words], check=True)
with open("new.py", "w", encoding="utf-8") as file:
    file.write("print(1/0)\n")
FOUND = {
    "findings": [{
        "title": "[P1] Divides by zero", "body": "This always fails.", "confidence_score": 0.9, "priority": 1,
        "code_location": {"absolute_file_path": os.path.abspath("new.py"), "line_range": {"start": 1, "end": 1}}}],
    "overall_correctness": "patch is incorrect", "overall_explanation": "It cannot run.",
    "overall_confidence_score": 0.9}
s.model.reply(call("r1", "exec_command", {"cmd": "git status --short"}))
s.model.reply(message(json.dumps(FOUND), "r2"))
since = a.mark()
review = a.result("review/start", {"threadId": th, "target": {"type": "uncommittedChanges"}})["turn"]["id"]
steer = {"threadId": th, "expectedTurnId": review, "input": [{"type": "text", "text": "and this"}]}
error = a.ask("turn/steer", steer)["error"]
s.check("a review takes no words either", takes_nothing(error))
a.until("turn/completed", since)
under = {p["turnId"] for p in s.named(a, since, "item/started") + s.named(a, since, "item/completed")}
ended = [(p["turn"]["id"], p["turn"]["status"]) for p in s.named(a, since, "turn/completed")]
s.same("its items and its end come under the id in the answer", (under, ended), ({review}, [(review, "completed")]))
found = {i["type"]: i for i in s.items(a, since)}
s.check("what it found comes again as a reply, word for word",
        found["agentMessage"]["text"] and found["agentMessage"]["text"] == found["exitedReviewMode"]["review"])
s.same("what the reviewer is told stands as a message, in the words the app knows",
       "".join(part["text"] for part in found["userMessage"]["content"]),
       "Review the current code changes (staged, unstaged, and untracked files) and provide prioritized findings.")
s.model.clear()

s.step("the conversation goes on")
s.model.reply(message("will fix", "m9"))
_, done = s.say(a, th, "fix it")
s.same("the next turn goes as ever", done["status"], "completed")
turns = a.result("thread/turns/list", {"threadId": th, "limit": 9, "itemsView": "full"})["data"]
own = [(t["status"], kinds(t)) for t in turns if t["id"] == review]
s.same("the history has the review by its id",
       own, [("completed", ["enteredReviewMode", "exitedReviewMode", "agentMessage"])])
reviewers = [(t["status"], t["completedAt"], t["durationMs"], kinds(t))
             for t in turns if t["id"] != review and t["rootTurnId"] == review]
s.same("and what the reviewer did as a turn that names it and was given no end", reviewers,
       [("interrupted", None, None, ["userMessage", "commandExecution"])])
s.end()
