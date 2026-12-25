"""What `/review` and `/compact` go by: the settings told just before them, every target, and a turn that runs already.
And the words a reviewer is told, by which the app knows the command again.

Relied on by crates/cm-chat/src/codex/slash/review.rs, crates/cm-chat/src/codex/conversation/orders.rs,
crates/cm-chat/src/codex/controls/mod.rs, crates/cm-chat/src/codex/conversation/rows.rs
"""
import json
import os
import subprocess

from bed.events import call, message
from bed.scene import WORK, Scene

GOOD = json.dumps({"findings": [], "overall_correctness": "patch is correct", "overall_explanation": "Nothing to say.",
                   "overall_confidence_score": 0.9})
STRICT = {"approvalPolicy": "on-request", "approvalsReviewer": "user", "sandboxPolicy": {"type": "readOnly"}}
CURRENT = {"type": "uncommittedChanges"}
FINDINGS = " Provide prioritized, actionable findings."

s = Scene("slash", model="gpt-5.5")
a = s.app()


def git(*words):
    return subprocess.run(["git", *words], check=True, capture_output=True, text=True).stdout.strip()


def asked():
    """What the model was asked on last: which one, how hard to think, how fast."""
    body = s.model.asked[-1]
    return body["model"], (body.get("reasoning") or {}).get("effort"), body.get("service_tier")


def review(target, first=None):
    """What the reviewer was told, once the review is over."""
    if first:
        s.model.reply(first)
    s.model.reply(message(GOOD, "r"))
    since = a.mark()
    a.result("review/start", {"threadId": th, "target": target})
    a.until("turn/completed", since)
    s.model.clear()
    items = s.items(a, since)
    kinds.append([item["type"] for item in items if "ReviewMode" in item["type"]])
    return next(part["text"] for item in items if item["type"] == "userMessage" for part in item["content"])


kinds = []
th = s.thread(a)
s.model.reply(message("hello", "m0"))
s.say(a, th, "hi")

s.step("outside of a repository")
s.same("a review runs, and the reviewer is told this", review(CURRENT),
       "Review the current code changes (staged, unstaged, and untracked files) and provide prioritized findings.")

git("init", "-q", "-b", "main")
git("config", "user.email", "lab")
git("config", "user.name", "lab")
git("commit", "-q", "--allow-empty", "-m", "first")
with open("new.py", "w", encoding="utf-8") as file:
    file.write("print(1/0)\n")
git("add", "new.py")
git("commit", "-q", "-m", "second")
sha = git("rev-parse", "HEAD")

s.step("settings told, and not waited for")
a.count += 1
a.send({"id": a.count, "method": "thread/settings/update", "params": {
    "threadId": th, **STRICT, "model": "gpt-5.6-luna", "effort": "low", "serviceTier": "priority"}})
review(CURRENT, call("w1", "exec_command", {"cmd": f"touch {WORK}/written-by-review"}))
s.same("a review goes by them", asked(), ("gpt-5.6-luna", "low", "priority"))
s.same("one that may write nothing writes nothing, and asks nobody",
       (os.path.exists(f"{WORK}/written-by-review"), a.open), (False, []))

s.step("what a reviewer is told")
for branch in ("main", "no-such-branch"):
    told = review({"type": "baseBranch", "branch": branch})
    begins = f"Review the code changes against the base branch '{branch}'. "
    s.check(f"against {branch}: the words begin and end so", told.startswith(begins) and told.endswith(FINDINGS))
COMMIT = "Review the code changes introduced by commit {}." + FINDINGS
s.same("a commit", review({"type": "commit", "sha": sha}), COMMIT.format(sha))
s.same("a commit with its title", review({"type": "commit", "sha": sha, "title": "second"}),
       COMMIT.format(f'{sha} ("second")'))
s.same("a commit there is not", review({"type": "commit", "sha": "0" * 40}), COMMIT.format("0" * 40))
s.same("words of one's own come as they are", review({"type": "custom", "instructions": "look only at the names"}),
       "look only at the names")
s.check("no words are refused",
        "error" in a.ask("review/start", {"threadId": th, "target": {"type": "custom", "instructions": "  "}}))
s.same("each review has its beginning and its end as items", {*map(tuple, kinds)},
       {("enteredReviewMode", "exitedReviewMode")})

s.step("a compaction after another change")
a.result("thread/settings/update", {"threadId": th, "model": "gpt-5.5", "effort": "high", "serviceTier": "default"})
s.model.reply(message("Summary: nothing much.", "c1"))
since = a.mark()
a.result("thread/compact/start", {"threadId": th})
a.until("turn/completed", since)
s.same("it goes by that", asked(), ("gpt-5.5", "high", None))
s.model.clear()

s.step("while a turn runs")
s.model.reply(message(" ".join(["word"] * 80), "long", pause=0.03))
since, turn = s.say(a, th, "talk", wait=False)
a.until("item/started", since, where=lambda p: p["item"]["type"] == "agentMessage")
a.result("review/start", {"threadId": th, "target": CURRENT})
a.result("thread/compact/start", {"threadId": th})
a.until("turn/completed", since, where=lambda p: p["turn"]["id"] != turn)
s.same("neither is refused: a review ends the turn, a compaction the review, so the app waits for the turn's end",
       [p["turn"]["status"] for p in s.named(a, since, "turn/completed")], ["interrupted", "interrupted"])
s.end()
