"""Plan mode outlives the client that asked for it, and the server too, until `default` is sent; a copy does not plan.

Relied on by crates/cm-chat/src/codex/controls/modes.rs, crates/cm-chat/src/codex/conversation/plan.rs,
crates/cm-daemon/src/chat/codex/settings.rs, apps/desktop/src/features/claudeChat/branch/branchActions.ts
"""
from bed.events import message
from bed.scene import Scene

MODEL = "gpt-5.5"
PLAN = "<proposed_plan>\n# Add a greeting\n\n- Write hello.txt\n</proposed_plan>"
PAGE = {"excludeTurns": True, "initialTurnsPage": {"limit": 20, "itemsView": "full"}}
ASKS = {"approvalPolicy": "on-request", "approvalsReviewer": "user"}
READING = {"type": "readOnly", "networkAccess": False}
WRITING = {"type": "workspaceWrite", "networkAccess": False}


def mode(kind, model=MODEL, effort="medium"):
    return {"mode": kind, "settings": {"model": model, "reasoning_effort": effort, "developer_instructions": None}}


def is_told_to_plan():
    """Whether the last thing the model was told of its mode is that it plans."""
    said = [p.get("text", "") for i in s.asked()["input"] if i.get("role") == "developer" for p in i["content"]]
    modes = [words for words in said if "<collaboration_mode>" in words]
    return bool(modes) and "Plan Mode" in modes[-1]


def says(client, thread, words, **params):
    s.model.reply(message("all right", "m"))
    return s.say(client, thread, words, **params)


def settings(client, since):
    """What the client heard of the settings: the mode, its model, the effort, the sandbox."""
    told = [params["threadSettings"] for params in s.named(client, since, "thread/settings/updated")]
    return [(each["collaborationMode"]["mode"], each["collaborationMode"]["settings"]["model"], each["effort"],
             each["sandboxPolicy"]["type"]) for each in told]


def stands(answer):
    """The mode and the sandbox a conversation was opened with."""
    return (answer.get("collaborationMode") or {}).get("mode"), answer["sandbox"]["type"]


def kinds(answer):
    return [[item["type"] for item in turn["items"]] for turn in answer["initialTurnsPage"]["data"]]


def begun_anew(program):
    program.terminate(), program.wait()
    return s.server()


s = Scene("plan_kept", model=MODEL)
program, path = s.server()
a = s.join("a", path)
th = s.thread(a, approvalPolicy="on-request", sandbox="workspace-write")

s.step("a plan")
s.model.reply(message("Here it is.\n" + PLAN + "\n", "m1", by_word=True))
since, _ = s.say(a, th, "plan a greeting", collaborationMode=mode("plan"), sandboxPolicy=READING,
                 approvalPolicy="on-request")
s.same("the settings that are told say so", settings(a, since), [("plan", MODEL, "medium", "readOnly")])
s.check("the model is told to plan", is_told_to_plan())
s.model.reply(message("Done.", "m2"))
_, turn = s.say(a, th, "and what else?")
second = turn["id"]

s.step("the next client says nothing of a mode")
a.end()
b = s.join("b", path)
got = b.result("thread/resume", {"threadId": th, **PAGE})
s.same("the answer says that it plans, and may only read", stands(got), ("plan", "readOnly"))
s.same("the plan is an item of its turn, before what was said beside it", kinds(got)[-1],
       ["userMessage", "plan", "agentMessage"])
says(b, th, "make it shorter")
s.check("the model still plans", is_told_to_plan())
b.end()

s.step("the server starts anew")
program, path = begun_anew(program)
c = s.join("c", path)
got = c.result("thread/resume", {"threadId": th, **PAGE, **ASKS, "sandbox": "read-only"})
s.same("the answer says that it plans, and may only read", stands(got), ("plan", "readOnly"))
says(c, th, "and now?")
s.check("the model still plans", is_told_to_plan())

s.step("a copy from before the second message")
copy = c.result("thread/fork", {"threadId": th, "excludeTurns": True, "approvalsReviewer": "user",
                                "beforeTurnId": second})
s.check("the answer says nothing of a mode", "collaborationMode" not in copy)
new = copy["thread"]["id"]
c.result("thread/unsubscribe", {"threadId": new})
got = c.result("thread/resume", {"threadId": new, **PAGE, **ASKS, "sandbox": "read-only"})
s.same("it does not plan", stands(got), ("default", "readOnly"))
s.same("the plan is the last there is in it", kinds(got), [["userMessage", "plan", "agentMessage"]])
says(c, new, "go on")
s.check("nor does the model", not is_told_to_plan())

s.step("back to the usual")
since, _ = says(c, th, "Implement the plan.", collaborationMode=mode("default"), sandboxPolicy=WRITING, effort="low")
s.same("the settings that are told say so, with the mode's effort and not the turn's", settings(c, since),
       [("default", MODEL, "medium", "workspaceWrite")])
s.check("the model plans no longer", not is_told_to_plan())
since, _ = says(c, th, "go on", effort="low")
s.same("an effort without a mode counts", settings(c, since), [("default", MODEL, "low", "workspaceWrite")])
refused = c.ask("turn/start", {"threadId": th, "input": [], "collaborationMode": {"mode": "default", "settings": {}}})
s.check("a mode has to name a model", "error" in refused)

s.step("a plan the person stops, and one they say more to")
s.model.reply(message("Thinking.\n" + PLAN + "\n" + " ".join(["slow"] * 200), "m7", pause=0.02))
since, turn = s.say(c, th, "stop me", wait=False, collaborationMode=mode("plan"), sandboxPolicy=READING)
c.until("item/plan/delta", since)
c.ask("turn/interrupt", {"threadId": th, "turnId": turn})
c.until("turn/completed", since)
s.same("no plan comes of the first", s.items(c, since, "plan"), [])
s.model.clear()
s.model.reply(message("First.\n" + PLAN + "\n" + " ".join(["slow"] * 60), "m8", pause=0.02))
s.model.reply(message("Second.\n" + PLAN.replace("hello", "goodbye") + "\n", "m9"))
since, turn = s.say(c, th, "a plan", wait=False)
c.until("item/plan/delta", since)
c.result("turn/steer", {"threadId": th, "expectedTurnId": turn, "input": [{"type": "text", "text": "goodbye, please"}]})
c.until("turn/completed", since)
s.same("the second is the one after their words", [item["text"] for item in s.items(c, since, "plan")],
       ["# Add a greeting\n\n- Write goodbye.txt\n"])
last, stopped = c.result("thread/turns/list", {"threadId": th, "limit": 2, "itemsView": "full"})["data"]
s.same("so its turn reads later", (last["status"], [item["type"] for item in last["items"]]),
       ("completed", ["userMessage", "userMessage", "plan", "agentMessage"]))
s.same("and the one that was stopped", (stopped["status"], [item["type"] for item in stopped["items"]]),
       ("interrupted", ["userMessage"]))
s.end()
