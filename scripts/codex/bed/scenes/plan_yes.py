"""What becomes of a plan: a yes is a message that everybody hears, words change it, and the history has it all.

Relied on by crates/cm-chat/src/codex/conversation/plan.rs, crates/cm-chat/src/codex/plan.rs,
crates/cm-chat/src/codex/past/plans.rs, crates/cm-chat/src/codex/controls/modes.rs
"""
from bed.events import call, message
from bed.scene import Scene

MODEL = "gpt-5.5"
PAGE = {"excludeTurns": True, "initialTurnsPage": {"limit": 20, "itemsView": "full"}}
READING = {"type": "readOnly", "networkAccess": False}
WRITING = {"type": "workspaceWrite", "networkAccess": False}
YES = "Implement the plan."


def plan(title):
    return f"<proposed_plan>\n# {title}\n\n- Write {title.split()[-1]}.txt\n</proposed_plan>"


def way(kind, sandbox):
    settings = {"model": MODEL, "reasoning_effort": "medium", "developer_instructions": None}
    return {"collaborationMode": {"mode": kind, "settings": settings}, "sandboxPolicy": sandbox,
            "approvalPolicy": "on-request", "approvalsReviewer": "user"}


def titles(items):
    return [i["text"].split("\n")[0] for i in items if i["type"] == "plan"]


def said(items):
    """The user's words among the items."""
    return [i["content"][0]["text"] for i in items if i["type"] == "userMessage"]


s = Scene("plan_yes", model=MODEL)
_, path = s.server()
a = s.join("a", path)
th = s.thread(a, approvalPolicy="on-request", sandbox="read-only")
s.step("a plan")
s.model.reply(message("Here it is.\n" + plan("Add a greeting") + "\n", "m1", by_word=True))
since, _ = s.say(a, th, "plan a greeting", **way("plan", READING))
s.same("the plan arrives", titles(s.items(a, since)), ["# Add a greeting"])

s.step("another client takes it up, and says yes")
b = s.join("b", path)
got = b.result("thread/resume", {"threadId": th, **PAGE})
s.same("whoever takes it up hears that it plans", got["collaborationMode"]["mode"], "plan")
since = a.mark()
s.model.reply(call("w1", "exec_command", {"cmd": "echo hello > greeting.txt && cat greeting.txt"}))
s.model.reply(message("Written.", "m2"))
s.say(b, th, YES, **way("default", WRITING))
a.until("turn/completed", since)
s.same("the first client hears the yes as a message, word for word", said(s.items(a, since)), [YES])
s.same("and that it plans no longer",
       [p["threadSettings"]["collaborationMode"]["mode"] for p in s.named(a, since, "thread/settings/updated")],
       ["default"])
s.same("the work is done in the new mode",
       [(i["status"], i["exitCode"]) for i in s.items(a, since, "commandExecution")], [("completed", 0)])
b.end()

s.step("another plan, changed by words, then a yes")
s.model.reply(message("Next.\n" + plan("Add a long farewell") + "\n", "m3", by_word=True))
s.say(a, th, "plan a farewell", **way("plan", READING))
s.model.reply(message("Shorter.\n" + plan("Add a farewell") + "\n", "m4", by_word=True))
since, _ = s.say(a, th, "make it shorter", **way("plan", READING))
s.same("the changed plan arrives as a plan of its own", titles(s.items(a, since)), ["# Add a farewell"])
s.model.reply(message("Written too.", "m5"))
s.say(a, th, YES, **way("default", READING))

s.step("read again later")
turns = a.result("thread/turns/list", {"threadId": th, "limit": 9, "itemsView": "full"})["data"]
s.same("every message opened a turn, the yes too, and each plan is in the turn it came in",
       [(*said(t["items"]), *titles(t["items"])) for t in reversed(turns)],
       [("plan a greeting", "# Add a greeting"), (YES,), ("plan a farewell", "# Add a long farewell"),
        ("make it shorter", "# Add a farewell"), (YES,)])
a.end()
s.end()
