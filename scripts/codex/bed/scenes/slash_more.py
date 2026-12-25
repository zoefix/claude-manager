"""The odd moments of a compaction and a review: in a conversation nobody spoke in yet, in one that plans, with a model
that fails, and stopped.

Relied on by crates/cm-chat/src/codex/conversation/rows.rs, crates/cm-chat/src/codex/controls/mod.rs,
crates/cm-chat/src/codex/past/whole.rs
"""
import json

from bed.events import message
from bed.model import Refusal
from bed.scene import Scene

GOOD = json.dumps({"findings": [], "overall_correctness": "patch is correct", "overall_explanation": "Nothing to say.",
                   "overall_confidence_score": 0.9})
CHANGES = {"type": "uncommittedChanges"}

s = Scene("slash_more", model="gpt-5.5")
a = s.app()


def run(method, thread, *replies, **params):
    """How the turn ends that comes of it, and the kinds of its items."""
    for reply in replies:
        s.model.reply(reply)
    since = a.mark()
    a.result(method, {"threadId": thread, **params})
    ended = a.until("turn/completed", since)["params"]["turn"]
    s.model.clear()
    return ended, [item["type"] for item in s.items(a, since)]


def history():
    return a.result("thread/turns/list", {"threadId": th, "limit": 20, "itemsView": "full"})["data"]


s.step("nothing was ever said")
th = s.thread(a)
ended, items = run("thread/compact/start", th, message("Summary: nothing.", "c0"))
s.same("a compaction can come before anything was said, and is one item", (ended["status"], items),
       ("completed", ["contextCompaction"]))
# For the sample.
history()
other = s.thread(a)
ended, items = run("review/start", other, message(GOOD, "r0"), target=CHANGES)
s.same("so can a review, which begins with an item of its own", (ended["status"], items[0]),
       ("completed", "enteredReviewMode"))

s.step("settings as a turn has them, to plan")
way = {"mode": "plan", "settings": {"model": "gpt-5.5", "reasoning_effort": "low", "developer_instructions": None}}
FULL = {"threadId": th, "approvalPolicy": "on-request", "approvalsReviewer": "user",
        "sandboxPolicy": {"type": "readOnly", "networkAccess": False}, "model": "gpt-5.5", "effort": "low",
        "collaborationMode": way}
since = a.mark()
a.result("thread/settings/update", FULL)
told = a.until("thread/settings/updated", since)["params"]["threadSettings"]
s.same("they are taken without a turn, and told",
       (told["collaborationMode"]["mode"], told["model"], told["effort"], told["sandboxPolicy"]["type"]),
       ("plan", "gpt-5.5", "low", "readOnly"))
ended, _ = run("review/start", th, message(GOOD, "r1"), target=CHANGES)
s.same("a review runs in a conversation that plans", ended["status"], "completed")
s.check("the same settings again are taken too", "error" not in a.ask("thread/settings/update", FULL))
# For the sample: a model that nobody knows, and back.
a.ask("thread/settings/update", {"threadId": th, "model": "no-such-model"})
a.ask("thread/settings/update", FULL)

s.step("the model fails")
refusal = Refusal(400, {"error": {"message": "made up by the test bed", "type": "invalid_request_error"}})
ended, _ = run("thread/compact/start", th, *[refusal] * 8)
s.same("a compaction ends as one that failed, and says why", (ended["status"], bool(ended["error"]["message"])),
       ("failed", True))

s.step("stopped")
s.model.reply(message(" ".join(["word"] * 80), "long", pause=0.05))
since = a.mark()
a.result("thread/compact/start", {"threadId": th})
begun = a.until("turn/started", since)["params"]["turn"]["id"]
a.result("turn/interrupt", {"threadId": th, "turnId": begun})
s.same("a compaction that is stopped ends as interrupted",
       a.until("turn/completed", since)["params"]["turn"]["status"], "interrupted")
stopped, failed, *_, first = [[item["type"] for item in turn["items"]] for turn in history()]
s.same("the history has the item of the one that got through, and none of the others", (first, failed, stopped),
       (["contextCompaction"], [], []))
s.end()
