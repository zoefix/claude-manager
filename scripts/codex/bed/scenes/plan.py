"""Plan mode: a plan comes as an item of its own, the mode holds until it is switched; and the model's to-do list.

Relied on by crates/cm-chat/src/codex/conversation/plan.rs, crates/cm-chat/src/codex/controls/modes.rs,
crates/cm-chat/src/codex/usage/panel.rs, crates/cm-instance/src/codex/settings.rs
"""
from bed.events import call, message
from bed.model import tools
from bed.scene import Scene

MODEL = "gpt-5.5"
PLAN = "# Add a greeting\n\n## Summary\n- Write hello.txt\n\n## Test Plan\n- Read it back\n"


def mode(kind, effort=None):
    return {"mode": kind, "settings": {"model": MODEL, "reasoning_effort": effort, "developer_instructions": None}}


def told_of_mode():
    """The last the model was told of the way it works."""
    said = [p.get("text", "") for i in s.asked()["input"] if i.get("role") == "developer" for p in i["content"]]
    return [words for words in said if words.startswith("<collaboration_mode>")][-1]


def modes(since):
    """The modes that everybody hears of."""
    return [p["threadSettings"]["collaborationMode"]["mode"] for p in s.named(a, since, "thread/settings/updated")]


s = Scene("plan", model=MODEL, more="[tools.update_plan]\nenabled = true\n")
a = s.app()
# For the sample.
a.ask("collaborationMode/list")
th = s.thread(a, approvalPolicy="on-request", sandbox="workspace-write")

s.step("a turn in plan mode that ends with a plan")
s.model.reply(message(f"Here is the plan.\n<proposed_plan>\n{PLAN}</proposed_plan>\n", "m1", by_word=True))
since, turn = s.say(a, th, "plan a greeting", collaborationMode=mode("plan", "medium"))
s.same("the switch is told", modes(since), ["plan"])
s.same("the plan is an item of its own, before the message, neither with the other's words",
       [(i["type"], i["text"]) for i in s.items(a, since) if i["type"] != "userMessage"],
       [("plan", PLAN), ("agentMessage", "Here is the plan.\n")])
plan = s.items(a, since, "plan")[0]
pieces = [p["delta"] for p in s.named(a, since, "item/plan/delta") if p["itemId"] == plan["id"]]
s.check("it comes in pieces before", len(pieces) > 1 and "".join(pieces) == PLAN)
s.same("nobody is asked, and the turn ends",
       ([n["method"] for n in a.notes[since:] if "id" in n], turn["status"]), ([], "completed"))
planning = told_of_mode()

s.step("a turn that says nothing about the mode")
s.model.reply(message("still planning", "m2"))
since, _ = s.say(a, th, "what about tests")
s.check("the mode holds", not modes(since) and told_of_mode() == planning)
# For the sample: a to-do list while it plans.
s.model.reply(call("u1", "update_plan", {"plan": [{"step": "one", "status": "in_progress"}]}))
s.model.reply(message("ok", "m3"))
s.say(a, th, "make a list")

s.step("the plan is carried out")
s.model.reply(call("u2", "update_plan", {"explanation": "Starting", "plan": [
    {"step": "Write hello.txt", "status": "in_progress"}, {"step": "Read it back", "status": "pending"}]}))
s.model.reply(call("w1", "exec_command", {"cmd": "echo hello > hello.txt && cat hello.txt"}))
s.model.reply(call("u3", "update_plan", {"plan": [
    {"step": "Write hello.txt", "status": "completed"}, {"step": "Read it back", "status": "completed"}]}))
s.model.reply(message("done", "m4"))
since, _ = s.say(a, th, "Implement the plan.", collaborationMode=mode("default"))
s.same("the switch back is told", modes(since), ["default"])
s.check("the model hears of it", told_of_mode() != planning)
s.same("its to-do list comes whole each time",
       [[(one["step"], one["status"]) for one in p["plan"]] for p in s.named(a, since, "turn/plan/updated")],
       [[("Write hello.txt", "inProgress"), ("Read it back", "pending")],
        [("Write hello.txt", "completed"), ("Read it back", "completed")]])
since = a.mark()
a.result("thread/settings/update", {"threadId": th, "collaborationMode": mode("plan")})
a.until("thread/settings/updated", since)
s.same("a switch without a turn is told too", modes(since), ["plan"])

s.step("without the setting for it")
bare = s.app("bare", args=["-c", "tools.update_plan.enabled=false"])
s.model.reply(message("hi", "m5"))
s.say(bare, s.thread(bare), "hello")
s.same("the model has a to-do list only where the settings say so",
       ["update_plan" in tools(s.model.asked[at]) for at in (0, -1)], [True, False])

s.step("read again later")
turns = a.result("thread/turns/list", {"threadId": th, "limit": 9, "itemsView": "full"})["data"]
s.same("the history has the plan in the turn that it came in, and the same",
       [i for i in turns[-1]["items"] if i["type"] == "plan"], [plan])

# For the sample: a client that did not turn experiments on, as the app does.
b = s.app("plain", experimental=False)
b.ask("collaborationMode/list")
other = b.result("thread/start", {"cwd": "/home/lab/work"})["thread"]["id"]
b.ask("turn/start", {"threadId": other, "input": [{"type": "text", "text": "x"}], "collaborationMode": mode("plan")})
s.end()
