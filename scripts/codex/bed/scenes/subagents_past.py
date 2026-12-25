"""What a sub-agent did, read from its own conversation once it is over: by a client that never heard of it, while it
works, and after the server started anew, without opening it.

Relied on by crates/cm-chat/src/codex/past/official.rs, crates/cm-daemon/src/codex/official.rs
"""
from bed.events import call, custom, message
from bed.model import thread_of
from bed.scene import Scene

KINDS = ("collabAgentToolCall", "subAgentActivity")

s = Scene("subagents_past", model="gpt-6.2-sol")
server, path = s.server()
a = s.join("a", path)
th = s.thread(a)


def main(body):
    return thread_of(body) == th


def sub(body):
    return thread_of(body) != th


def agent(call_id, name, args):
    return call(call_id, name, args, namespace="collaboration")


def turns(client, thread):
    """Its turns, the newest first: how each ended, and the kinds of its items."""
    page = client.result("thread/turns/list", {"threadId": thread, "limit": 5, "itemsView": "full"})["data"]
    return [(turn["status"], [item["type"] for item in turn["items"]]) for turn in page]


def begun_by(client, thread, turn):
    """The conversations of the sub-agents that a turn started, as the history has it."""
    page = client.result("thread/items/list", {"threadId": thread, "turnId": turn, "limit": 50})["data"]
    items = [entry["item"] for entry in page if entry["item"]["type"] in KINDS]
    items = [item for item in items if item.get("kind") == "started" or item.get("tool") == "spawnAgent"]
    return [item.get("agentThreadId") or item["receiverThreadIds"][0] for item in items]


s.step("one that runs two commands and answers, then has something more to do")
s.model.reply(agent("s1", "spawn_agent", {"task_name": "counter", "message": "Count the files", "fork_turns": "none"}),
              when=main)
s.model.reply(agent("s2", "wait_agent", {"timeout_ms": 20000}), when=main)
s.model.reply(agent("s3", "followup_task", {"target": "counter", "message": "And the folders"}), when=main)
s.model.reply(agent("s4", "wait_agent", {"timeout_ms": 20000}), when=main)
s.model.reply(message("Three files, one folder", "m1"), when=main)
s.model.reply(custom("x1", "exec", 'text(await tools.exec_command({cmd: "echo 3 > count.txt"})); '
                                   'text(await tools.exec_command({cmd: "false"}));'), when=sub)
s.model.reply(message("There are three files", "m2"), when=sub)
s.model.reply(custom("x2", "exec", 'text(await tools.exec_command({cmd: "echo one"}));'), when=sub)
s.model.reply(message("There is one folder", "m3"), when=sub)
since, first = s.say(a, th, "how many files are there")
s.same("the main turn gets through", first["status"], "completed")
child = next(item for item in s.items(a, since) if item["type"] in KINDS)["agentThreadId"]

s.step("one that is stopped in the middle of its words")
s.model.clear()
s.model.reply(agent("s5", "spawn_agent", {"task_name": "slow_one", "message": "Take your time", "fork_turns": "none"}),
              when=main)
s.model.reply(message("I started it", "m4"), when=main)
s.model.reply(message(" ".join(["slow"] * 400), "m5", pause=0.02), when=sub)
since, second = s.say(a, th, "start a slow one")
begun = a.until("turn/started", since, where=lambda p: p["threadId"] not in (th, child))["params"]
slow = begun["threadId"]
a.until("item/agentMessage/delta", since, where=lambda p: p["threadId"] == slow)
b = s.join("b", path)
s.same("whoever never heard of it reads the turn that runs", turns(b, slow), [("inProgress", [])])
a.result("turn/interrupt", {"threadId": slow, "turnId": begun["turn"]["id"]})
a.until("turn/completed", since, where=lambda p: p["threadId"] == slow)
s.same("and that it was stopped", turns(b, slow), [("interrupted", [])])
b.end()
s.model.clear()

s.step("one of a model of the older kind")
old = s.thread(a, model="gpt-5.6-luna")
s.model.reply(call("t1", "tool_search", {"query": "spawn agent", "limit": 8}))
s.model.reply(message("looked", "m10"))
s.say(a, old, "what agents are there")
s.model.clear()
s.model.reply(call("v1", "spawn_agent", {"message": "Count the files"}, namespace="multi_agent_v1"),
              when=lambda body: thread_of(body) == old)
s.model.reply(message("There are three", "m12"), when=lambda body: thread_of(body) != old)
s.model.reply(message("Started", "m11"), when=lambda body: thread_of(body) == old)
since, third = s.say(a, old, "start one")
its = next(item for item in s.items(a, since) if item["type"] in KINDS)["receiverThreadIds"][0]
s.check("it gets through", a.until("turn/completed", since, where=lambda p: p["threadId"] == its))
s.model.clear()

s.step("once the server started anew, by a client that opens nothing")
a.end()
server.terminate(), server.wait()
_, path = s.server()
c = s.join("c", path)
s.same("the history of each turn names the conversation of the one it started",
       [begun_by(c, thread, turn["id"]) for thread, turn in ((th, first), (th, second), (old, third))],
       [[child], [slow], [its]])
s.same("the turns of each are there with all that it did",
       [turns(c, child), turns(c, slow), turns(c, its)],
       [[("completed", ["commandExecution", "agentMessage"]),
         ("completed", ["commandExecution", "commandExecution", "agentMessage"])],
        [("interrupted", [])], [("completed", ["userMessage", "agentMessage"])]])
s.check("nothing is opened by that", not {child, slow, its} & set(c.result("thread/loaded/list")["data"]))
s.end()
