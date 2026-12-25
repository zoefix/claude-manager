"""Our client is gone and a new one takes the conversation up with a page of turns: what the page holds, what comes
after it, and which requests are made again.

Relied on by crates/cm-chat/src/codex/conversation/link.rs, crates/cm-chat/src/codex/conversation/history.rs,
crates/cm-chat/src/codex/conversation/cards.rs, crates/cm-chat/src/codex/conversation/subagents.rs
"""
# alone: nine conversations one after another, too close to the time limit when the processors are busy
import os
import time

from bed.client import until
from bed.events import call, custom, message, patch
from bed.model import thread_of
from bed.scene import Scene

s = Scene("engine_resume", model="gpt-5.5")
_, path = s.server()
YES = {"decision": "accept"}
NO = {"decision": "decline"}
PAGE = {"excludeTurns": True, "initialTurnsPage": {"limit": 20, "itemsView": "full"}}
ASKING = {"approvalPolicy": "untrusted", "sandbox": "workspace-write"}


def begin(name, *replies, words="go", model="gpt-5.5", **params):
    """A client of its own opens a conversation and says something."""
    client = s.join(name, path)
    th = s.thread(client, model=model, **params)
    for reply in replies:
        s.model.reply(*reply)
    since, turn = s.say(client, th, words, wait=False, clientUserMessageId=f"mine-{name}")
    return client, th, since, turn


def back(name, th):
    """The next client takes the conversation up."""
    client = s.join(name, path)
    return client, resume(client, th)


def resume(client, th):
    return client.ask("thread/resume", {"threadId": th, **PAGE})["result"]


def newest(got):
    """The state of a conversation just taken up, that of its newest turn, and the items of that."""
    turn = got["initialTurnsPage"]["data"][0]
    items = [i["type"] if i["completedAtMs"] else f"{i['type']} (open)" for i in turn["items"]]
    return [got["thread"]["status"]["type"], turn["status"], *items]


def ended(client, th, since=0):
    note = client.until("turn/completed", since, where=lambda p: p["threadId"] == th)
    return note and note["params"]["turn"]["status"]


def item(got, kind):
    return next((i for t in got["initialTurnsPage"]["data"] for i in t["items"] if i["type"] == kind), None)


def heard(client, th, since=0):
    """The notes about one conversation."""
    return [n for n in client.notes[since:] if (n.get("params") or {}).get("threadId") == th]


def asked(question):
    return question and (question["id"], question["method"], question["params"])


def written(name):
    """Whether a command has made this file yet."""
    return until(lambda: os.path.exists(name))


def until_told(name):
    """The words of a command that has begun once NAME.begun is there and goes on until NAME.go is there."""
    return f"echo up; touch {name}.begun; until [ -e {name}.go ]; do sleep 0.1; done; echo down"


s.step("in the middle of the words")
whole = " ".join(f"w{i}" for i in range(150))
a, th, since, _ = begin("a1", [message(whole, "m1", pause=0.03)])
a.until("item/agentMessage/delta", since)
time.sleep(0.4)
a.end()
b, got = back("b1", th)
s.same("the page has the turn that runs, with what is being said", newest(got),
       ["active", "inProgress", "userMessage", "agentMessage (open)"])
s.same("with excludeTurns the turns come in the page alone", got["thread"]["turns"], [])
half = item(got, "agentMessage")["text"]
s.check("the page holds the words so far", 0 < len(half) < len(whole) and whole.startswith(half))
s.same("the new client hears how the turn ends", ended(b, th), "completed")
after = "".join(n["params"]["delta"] for n in b.notes if n["method"] == "item/agentMessage/delta")
s.check("the words in the page and the pieces that come after make the whole, nothing twice and nothing missing",
        half + after == whole)
s.check("item/started of what is being said does not come again, item/completed has the whole",
        not s.items(b, 0, "agentMessage", "item/started") and s.items(b, 0, "agentMessage")[0]["text"] == whole)
b.end()

s.step("while a command runs")
a, th, since, _ = begin("a2", [call("c1", "exec_command", {"cmd": until_told("c1"), "yield_time_ms": 20000})],
                        [message("it is done", "m2")])
a.until("item/started", since, where=lambda p: p["item"]["type"] == "commandExecution")
written("c1.begun")
time.sleep(0.5)
a.end()
b, got = back("b2", th)
s.same("the page has the command as one that runs", newest(got),
       ["active", "inProgress", "userMessage", "commandExecution (open)"])
running = item(got, "commandExecution")
s.same("thread/backgroundTerminals/list has a command that runs",
       [t["itemId"] for t in b.result("thread/backgroundTerminals/list", {"threadId": th})["data"]], [running["id"]])
open("c1.go", "w").close()
s.same("the new client hears how the turn ends", ended(b, th), "completed")
pieces = "".join(n["params"]["delta"] for n in b.notes if n["method"] == "item/commandExecution/outputDelta")
s.same("what a command had written before is in neither the page nor the pieces, only in item/completed",
       [running["aggregatedOutput"], pieces, s.items(b, 0, "commandExecution")[0]["aggregatedOutput"]],
       [None, "down\n", "up\ndown\n"])
b.end()

s.step("while a card is open")
a, th, since, _ = begin("a3", [call("k1", "exec_command", {"cmd": "echo yes > card.txt"})], [message("written", "m3")],
                        **ASKING)
first = a.question()
a.end()
b, got = back("b3", th)
s.same("thread/resume tells that the conversation waits for a yes", got["thread"]["status"],
       {"type": "active", "activeFlags": ["waitingOnApproval"]})
s.same("the page has the command as one that runs", newest(got),
       ["active", "inProgress", "userMessage", "commandExecution (open)"])
again = b.question()
s.check("the same request comes again, with the same id and the same words", asked(again) == asked(first))
resume(b, th)
more = b.question(2)
s.check("the request comes once more when the same client takes the conversation up again", asked(more) == asked(first))
b.answer(again, YES)
s.same("one answer is enough for a request that came three times",
       [ended(b, th), s.items(b, 0, "commandExecution")[0]["status"]], ["completed"] * 2)
s.same("a request that came three times is told to be over once",
       [p["requestId"] for p in s.named(b, 0, "serverRequest/resolved")], [first["id"]])
b.end()

s.step("while a card for changed files is open")
a, th, since, _ = begin("a4", [patch("p1", "*** Begin Patch\n*** Add File: made.txt\n+made\n*** End Patch\n")],
                        [message("made", "m4")], **ASKING)
first = a.question()
a.end()
b, got = back("b4", th)
s.same("the page has the change as an open one", newest(got),
       ["active", "inProgress", "userMessage", "fileChange (open)"])
again = b.question()
s.check("the request for changed files comes again", asked(again) == asked(first))
change = item(got, "fileChange")
s.same("a request for changed files names the item and says nothing of the change",
       [again["params"]["itemId"], "changes" in again["params"]], [change["id"], False])
s.same("the page has the change itself",
       [(c["path"].rsplit("/", 1)[-1], c["kind"], c["diff"]) for c in change["changes"]],
       [("made.txt", {"type": "add"}, "made\n")])
b.answer(again, YES)
s.same("after the answers the turn goes on to its end", ended(b, th), "completed")
b.end()

s.step("while two cards are open")
both = '''const both = await Promise.all([
  tools.exec_command({cmd: "echo one > one.txt"}), tools.exec_command({cmd: "echo two > two.txt"})]); text("both");'''
a, th, since, _ = begin("a5", [custom("x1", "exec", both)], [message("both", "m5")], model="gpt-6.2-sol", **ASKING)
first = [a.question(), a.question()]
a.end()
b, got = back("b5", th)
s.same("the page has both commands that wait for a yes", newest(got),
       ["active", "inProgress", "userMessage", "commandExecution (open)", "commandExecution (open)"])
again = [b.question(), b.question()]
s.check("two open requests come again in the same order", [asked(q) for q in again] == [asked(q) for q in first])
b.answer(again[0], YES)
s.check("the command that is accepted runs at once",
        written("one.txt" if "one.txt" in again[0]["params"]["command"] else "two.txt"))
time.sleep(1)  # item/completed for it comes now, or only after the other answer: not always the same
b.answer(again[1], NO)  # the other way round the program ends with the refusal, and the accepted command with it
s.same("after the answers the turn goes on to its end", ended(b, th), "completed")
s.same("each command went by its own answer", [
    i["status"] for q in again for i in s.items(b, 0, "commandExecution") if i["id"] == q["params"]["itemId"]],
    ["completed", "declined"])
b.end()

s.step("while a sub-agent waits for a yes")
s.model.clear()


def agent(call_id, name, args):
    return call(call_id, name, args, namespace="collaboration")


def of_main(body):
    return thread_of(body) == main


def of_sub(body):
    return thread_of(body) != main


def count_up(number):
    """The main conversation starts a sub-agent and waits for it; the sub-agent needs a yes."""
    s.model.reply(agent(f"s{number}", "spawn_agent", {
        "task_name": f"counter_{number}", "message": "Count", "fork_turns": "none"}), when=of_main)
    s.model.reply(agent(f"w{number}", "wait_agent", {"timeout_ms": 60000}), when=of_main)
    s.model.reply(message("It is counted", f"t{number}"), when=of_main)
    s.model.reply(message("I will count", f"n{number}"), custom(
        f"x{number}", "exec", 'text(await tools.exec_command({cmd: "echo 3 > count.txt"}));'), when=of_sub)
    s.model.reply(message("There are three", f"o{number}"), when=of_sub)


a = s.join("a6", path)
main = s.thread(a, model="gpt-6.2-sol", **ASKING)
count_up(1)
s.say(a, main, "how many", wait=False)
first = a.question()
sub = first["params"]["threadId"]
time.sleep(0.5)
a.end()
b, got = back("b6", main)
s.same("the main conversation waits for the sub-agent", newest(got),
       ["active", "inProgress", "userMessage", "subAgentActivity", "collabAgentToolCall (open)"])
s.same("the page names the sub-agent's conversation", item(got, "subAgentActivity")["agentThreadId"], sub)
s.check("only the main conversation is taken up: nobody asks, and nothing is told of the sub-agent",
        not b.question(2) and not heard(b, sub))
s.same("thread/list has the sub-agent, and that it is at work", [
    (t["id"], t["status"]["type"]) for t in b.result("thread/list", {"parentThreadId": main, "limit": 9})["data"]],
    [(sub, "active")])
got = resume(b, sub)
s.same("a sub-agent can be taken up like any other conversation", newest(got),
       ["active", "inProgress", "agentMessage", "commandExecution (open)"])
again = b.question()
s.check("once the sub-agent is taken up too, its request comes again", asked(again) == asked(first))
b.answer(again, YES)
s.same("the sub-agent and the main conversation come to their end", [ended(b, sub), ended(b, main)], ["completed"] * 2)

s.step("a sub-agent that starts after we came back")
mark = b.mark()
count_up(2)
s.say(b, main, "count again", wait=False)
question = b.question()
new = question["params"]["threadId"]
s.check("the request of a sub-agent that starts later comes without another thread/resume", new not in (main, sub))
b.answer(question, YES)
s.same("the sub-agent and the main conversation come to their end",
       [ended(b, new, mark), ended(b, main, mark)], ["completed"] * 2)
b.end()
s.model.clear()

s.step("a turn that is over")
a, th, since, _ = begin("a7", [message("over", "m7")])
ended(a, th, since)
time.sleep(0.5)
a.end()
b, got = back("b7", th)
s.same("the page has a turn that is over whole", newest(got), ["idle", "completed", "userMessage", "agentMessage"])
s.same("a page with nothing before it has no nextCursor", got["initialTurnsPage"]["nextCursor"], None)
time.sleep(0.5)
b.end()

s.step("a command of the last turn still runs in the background")
a, th, since, _ = begin("a8", [call("c2", "exec_command", {"cmd": until_told("c2"), "yield_time_ms": 300}),
                              call("c3", "exec_command", {"cmd": "echo here; sleep 600.3", "yield_time_ms": 300})],
                        [message("both run", "m8")])
ended(a, th, since)
time.sleep(0.3)
a.end()
b, got = back("b8", th)
s.same("the page does not have the commands that outlived their turn", newest(got),
       ["idle", "completed", "userMessage", "agentMessage"])
listed = {t["itemId"]: t for t in b.result("thread/backgroundTerminals/list", {"threadId": th})["data"]}
s.same("thread/backgroundTerminals/list has those commands, by the ids of their items (in no particular order)",
       sorted(listed),
       ["c2", "c3"])
s.same("thread/backgroundTerminals/list has a command as the model wrote it", listed["c2"]["command"], until_told("c2"))
open("c2.go", "w").close()
b.until("item/completed", 0, where=lambda p: p["item"]["id"] == "c2")
s.same("a command that outlived its turn can be terminated", b.result("thread/backgroundTerminals/terminate", {
    "threadId": th, "processId": listed["c3"]["processId"]}), {"terminated": True})
b.until("item/completed", 0, where=lambda p: p["item"]["id"] == "c3")
s.same("the ends of such commands come with the id of the turn that is over",
       {p["turnId"] for p in s.named(b, 0, "item/completed")},
       {got["initialTurnsPage"]["data"][0]["id"]})
s.same("of two such commands one ends well, the terminated one has failed (its exit code is not always the same)", [
    (i["id"], i["status"], i["exitCode"] == 0, i["aggregatedOutput"]) for i in s.items(b, 0, "commandExecution")],
    [("c2", "completed", True, "up\ndown\n"), ("c3", "failed", False, "here\n")])
time.sleep(0.3)
page = b.result("thread/turns/list", {"threadId": th, "limit": 1, "itemsView": "full"})["data"][0]["items"]
s.same("the history has such commands once they are over, behind the words that were said later",
       [i["type"] for i in page],
       ["userMessage", "agentMessage", "commandExecution", "commandExecution"])
s.same("startedAtMs tells where such commands belong",
       [i["type"] for i in sorted(page, key=lambda i: i["startedAtMs"])],
       ["userMessage", "commandExecution", "commandExecution", "agentMessage"])
b.end()

s.step("more than twenty turns")
a = s.join("a9", path)
th = s.thread(a)
for n in range(23):
    s.model.reply(message(f"answer {n}", f"r{n}", by_word=False))
    s.say(a, th, f"question {n}", clientUserMessageId=f"mine-{n}")
a.end()
b, got = back("b9", th)
page = got["initialTurnsPage"]
s.same("the page has the last twenty, the newest first", [t["items"][0]["clientId"] for t in page["data"]],
       [f"mine-{n}" for n in range(22, 2, -1)])
older = b.result("thread/turns/list", {"threadId": th, "cursor": page["nextCursor"], "limit": 20, "itemsView": "full"})
s.same("the nextCursor of the page leads to the turns before", [t["items"][0]["clientId"] for t in older["data"]],
       ["mine-2", "mine-1", "mine-0"])
s.same("the last page has no nextCursor", older["nextCursor"], None)
s.end()
