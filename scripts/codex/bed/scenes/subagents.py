"""Sub-agents: started by the model, conversations of their own, whose events and questions come to whoever has the
main one, and who has to be stopped apart from it.

Relied on by crates/cm-chat/src/codex/conversation/subagents.rs, crates/cm-chat/src/codex/conversation/threads.rs,
crates/cm-chat/src/codex/rows/other.rs, crates/cm-daemon/src/codex/threads.rs
"""
from bed.events import call, custom, message
from bed.model import thread_of
from bed.scene import Scene

ASK = "item/commandExecution/requestApproval"
YES = {"decision": "accept"}

s = Scene("subagents", model="gpt-6.2-sol")
_, path = s.server()
a = s.join("a", path)
th = s.thread(a, approvalPolicy="untrusted", sandbox="danger-full-access")


def main(body):
    return thread_of(body) == th


def sub(body):
    return thread_of(body) != th


def agent(call_id, name, args):
    return call(call_id, name, args, namespace="collaboration")


def spawn(call_id, name, words):
    return agent(call_id, "spawn_agent", {"task_name": name, "message": words, "fork_turns": "none"})


def activity(client, since, name):
    """What the main conversation tells of the sub-agent of this name, and by which id."""
    items = [n["params"]["item"] for n in client.notes[since:]
             if n["method"] == "item/completed" and n["params"]["threadId"] == th]
    return [(i["kind"], i["agentThreadId"]) for i in items
            if i["type"] == "subAgentActivity" and i["agentPath"] == f"/root/{name}"]


def is_named_first(client, since, thread):
    """Whether an item names the sub-agent before anything else is heard of it: what comes sooner is lost. How it
    stands and that its turn began may be, as its first item says so too."""
    for note in client.notes[since:]:
        params = note.get("params") or {}
        if thread in str(params.get("item")):
            return True
        if params.get("threadId") == thread and note["method"] not in ("thread/status/changed", "turn/started"):
            return False
    return False


def steps(client, since, thread):
    """The turn of a conversation as a client hears it: that it began, what it asked, how it ended."""
    heard = []
    for note in client.notes[since:]:
        params = note.get("params") or {}
        if params.get("threadId") == thread and note["method"] in ("turn/started", ASK, "turn/completed"):
            heard.append(params["turn"]["status"] if "turn" in params else "asks")
    return heard


def over(client, since, thread):
    ended = client.until("turn/completed", since, where=lambda p: p["threadId"] == thread)
    return ended and ended["params"]["turn"]["status"]


def begun(since):
    """The sub-agent that began to work: its conversation and its turn."""
    params = a.until("turn/started", since, where=lambda p: p["threadId"] != th)["params"]
    return params["threadId"], params["turn"]["id"]


s.step("the model starts a sub-agent, waits for it, and answers")
s.model.reply(spawn("s1", "counter", "Count the files"), when=main)
s.model.reply(agent("s2", "wait_agent", {"timeout_ms": 10000}), when=main)
s.model.reply(message("It found three files", "m1"), when=main)
s.model.reply(custom("x1", "exec", 'text(await tools.exec_command({cmd: "echo 3 > count.txt"}));'), when=sub)
s.model.reply(message("There are three files", "m2"), when=sub)
since, asked, turn = s.drive(a, th, "how many files are there", [YES])
child = asked[0]["params"]["threadId"]
s.check("a sub-agent asks under its own thread id", asked[0]["method"] == ASK and child != th)
s.same("items of the main conversation name it by that id, as it starts and as it is done",
       activity(a, since, "counter"), [("started", child), ("completed", child)])
s.check("a sub-agent is named before anything it does is heard", is_named_first(a, since, child))
s.same("the turn of a sub-agent is heard without a request for that",
       steps(a, since, child), ["inProgress", "asks", "completed"])
s.same("the main turn goes on to its end", turn and turn["status"], "completed")

s.step("reading the sub-agent's conversation")
read = a.result("thread/read", {"threadId": child, "includeTurns": True})["thread"]
s.same("a sub-agent's conversation names the main one as its parent, and stands still",
       [read["parentThreadId"], read["status"]], [th, {"type": "idle"}])
page = a.result("thread/turns/list", {"threadId": child, "limit": 5, "itemsView": "full"})["data"]
s.same("a sub-agent's history is read like any other's", [[item["type"] for item in each["items"]] for each in page],
       [["commandExecution", "agentMessage"]])
s.same("the list of conversations leaves sub-agents out",
       [each["id"] for each in a.result("thread/list", {"limit": 9})["data"]], [th])
s.same("the list of the loaded conversations has sub-agents too",
       sorted(a.result("thread/loaded/list")["data"]), sorted([th, child]))
listed = a.result("thread/list", {"limit": 9, "parentThreadId": th})["data"]
s.same("asked for by its parent a sub-agent is listed, with its parent and its path",
       [[x["id"], x["parentThreadId"], x["source"]["subAgent"]["thread_spawn"]["agent_path"]] for x in listed],
       [[child, th, "/root/counter"]])
s.check("a sub-agent that is listed has a nickname", all(isinstance(each["agentNickname"], str) for each in listed))

s.step("a second client that joined only the main conversation")
b = s.join("b", path)
b.result("thread/resume", {"threadId": th, "excludeTurns": True})
s.model.reply(spawn("s3", "second", "Write a file"), when=main)
s.model.reply(agent("s4", "wait_agent", {"timeout_ms": 10000}), when=main)
s.model.reply(message("Done", "m1"), when=main)
s.model.reply(custom("x1", "exec", 'text(await tools.exec_command({cmd: "echo 4 > more.txt"}));'), when=sub)
s.model.reply(message("Written", "m2"), when=sub)
heard = b.mark()
since, asked, turn = s.drive(a, th, "write one more", [YES])
over(b, heard, th)
second = asked[0]["params"]["threadId"]
s.same("a second client hears of a sub-agent that starts later, and is asked too",
       [activity(b, heard, "second"), steps(b, heard, second)],
       [[("started", second), ("completed", second)], ["inProgress", "asks", "completed"]])
s.check("the second client too hears a sub-agent's name before anything it does", is_named_first(b, heard, second))

s.step("the user speaks to the sub-agent")
s.model.reply(message("Still three", "m3"), when=sub)
since, done = s.say(a, child, "are you sure")
s.check("to speak to a sub-agent is refused", done is None)
s.model.clear()

s.step("the main turn ends while the sub-agent still works; then it is stopped by us")
s.model.reply(spawn("s7", "slow_one", "Take your time"), when=main)
s.model.reply(message("I started it", "m4"), when=main)
s.model.reply(message(" ".join(["slow"] * 400), "m5", pause=0.02), when=sub)
since, done = s.say(a, th, "start a slow one")
other, its_turn = begun(since)
s.same("the main turn does not wait at its end for a sub-agent", [done and done["status"], steps(a, since, other)],
       ["completed", ["inProgress"]])
a.result("turn/interrupt", {"threadId": other, "turnId": its_turn})
s.same("a stop with a sub-agent's own ids ends its turn", over(a, since, other), "interrupted")
s.model.clear()

s.step("the main turn is stopped while it waits for a sub-agent")
s.model.reply(spawn("s5", "third", "Take your time"), when=main)
s.model.reply(agent("s6", "wait_agent", {"timeout_ms": 20000}), when=main)
s.model.reply(message(" ".join(["slow"] * 200), "m6", pause=0.02), when=sub)
since, turn = s.say(a, th, "start another and wait", wait=False)
third, _ = begun(since)
a.until("item/agentMessage/delta", since, where=lambda p: p["threadId"] == third)
a.result("turn/interrupt", {"threadId": th, "turnId": turn})
s.same("a stop of the main turn leaves its sub-agent at work", [over(a, since, th), steps(a, since, third)],
       ["interrupted", ["inProgress"]])
s.same("a sub-agent works on to its end though the main turn was stopped", over(a, since, third), "completed")
told = a.until("item/completed", since, where=lambda p: p["threadId"] == th and p["item"].get("kind") == "completed")
s.same("the end of a sub-agent is told in the main conversation, under the turn that is long over",
       told and told["params"]["turnId"], turn)
s.model.clear()

s.step("the model stops a sub-agent itself")
s.model.reply(spawn("s8", "fourth", "Take your time"), when=main)
s.model.reply(agent("s9", "interrupt_agent", {"target": "fourth"}), when=main)
s.model.reply(message("Stopped it", "m8"), when=main)
s.model.reply(message(" ".join(["slow"] * 200), "m9", pause=0.02), when=sub)
since, done = s.say(a, th, "start one and stop it")
fourth, _ = begun(since)
s.same("an item tells that the model stopped a sub-agent, whose turn is interrupted",
       [activity(a, since, "fourth"), over(a, since, fourth)],
       [[("started", fourth), ("interrupted", fourth)], "interrupted"])
s.model.clear()

s.step("a model of the older kind (gpt-5.6-luna)")
old = s.thread(a, model="gpt-5.6-luna", approvalPolicy="never")
s.model.reply(call("t1", "tool_search", {"query": "spawn agent", "limit": 8}))
s.model.reply(message("looked", "m10"))
s.say(a, old, "what agents are there")
s.model.clear()
s.model.reply(call("v1", "spawn_agent", {"message": "Count the files"}, namespace="multi_agent_v1"),
              when=lambda body: thread_of(body) == old)
s.model.reply(message("There are three", "m12"), when=lambda body: thread_of(body) != old)
s.model.reply(message("Started", "m11"), when=lambda body: thread_of(body) == old)
since, done = s.say(a, old, "start one")
calls = s.items(a, since, "collabAgentToolCall")
s.same("with an older model the item of the call has another form",
       [[each["tool"], each["prompt"], each["status"]] for each in calls],
       [["spawnAgent", "Count the files", "completed"]])
started = a.until("turn/started", since, where=lambda p: p["threadId"] != old)["params"]["threadId"]
s.same("with an older model that item names the sub-agent it started", calls[0]["receiverThreadIds"], [started])
s.check("with an older model too a sub-agent is named before anything it does is heard",
        is_named_first(a, since, started))
s.end()
