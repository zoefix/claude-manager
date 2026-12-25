"""What is rarer: idle sub-agents that get more to do, sub-agents of sub-agents, stops with an empty id, reviews, a page
read at the very moment a turn ends, and words that a hook refuses.

Relied on by crates/cm-chat/src/codex/conversation/subagents.rs, crates/cm-chat/src/codex/conversation/stop.rs,
crates/cm-chat/src/codex/conversation/history.rs, crates/cm-chat/src/codex/usage/blocked.rs
"""
# alone: many conversations one after another, too close to the time limit when the processors are busy
import os
import subprocess
import time

from bed.events import call, custom, message
from bed.model import thread_of
from bed.scene import Scene

s = Scene("engine_more", model="gpt-5.5")
_, path = s.server()
YES = {"decision": "accept"}
PAGE = {"excludeTurns": True, "initialTurnsPage": {"limit": 20, "itemsView": "full"}}
SMART = {"model": "gpt-6.2-sol", "approvalPolicy": "untrusted", "sandbox": "workspace-write"}


def post(client, method, params):
    """Sends a request and does not wait for its answer."""
    client.count += 1
    client.send({"id": client.count, "method": method, "params": params})
    return client.count


def answer(client, number):
    client.wait(lambda: number in client.answers)
    got = client.answers.pop(number, {})
    return got.get("error") or got.get("result")


def ask(client, method, params):
    return answer(client, post(client, method, params))


def resume(client, th):
    return ask(client, "thread/resume", {"threadId": th, **PAGE})


def text(words):
    return [{"type": "text", "text": words}]


def slow(item_id, count=60):
    return message(" ".join(f"w{i}" for i in range(count)), item_id, pause=0.03)


def ended(client, th, since=0):
    note = client.until("turn/completed", since, where=lambda p: p["threadId"] == th)
    return note and note["params"]["turn"]["status"]


def heard(client, th, since=0):
    return [n["method"] for n in client.notes[since:] if (n.get("params") or {}).get("threadId") == th]


def kept(client, th):
    """The last turn as history has it."""
    page = ask(client, "thread/turns/list", {"threadId": th, "limit": 1, "itemsView": "full"})["data"]
    return [(t["status"], [i.get("clientId") or i["type"] for i in t["items"]]) for t in page]


def agent(call_id, name, args):
    return call(call_id, name, args, namespace="collaboration")


def of(th):
    return lambda body: thread_of(body) == th


def not_of(th):
    return lambda body: thread_of(body) != th


def listed(client, names, **which):
    """Which of the conversations a listing has, by our names for them, and whether they are loaded."""
    page = ask(client, "thread/list", {**which, "limit": 9})["data"]
    return sorted((names.get(t["id"], "?"), t["status"]["type"]) for t in page)


s.step("a sub-agent that is done and idle gets more to do, after another client took up the main conversation alone")
a = s.join("a1", path)
main = s.thread(a, **SMART)
s.model.reply(agent("s1", "spawn_agent", {"task_name": "helper", "message": "Say hello", "fork_turns": "none"}),
              when=of(main))
s.model.reply(agent("w1", "wait_agent", {"timeout_ms": 60000}), when=of(main))
s.model.reply(message("It said hello", "t1"), when=of(main))
s.model.reply(message("Hello", "h1"), when=not_of(main))
since, _ = s.say(a, main, "start a helper")
sub = next(i["agentThreadId"] for i in s.items(a, since, "subAgentActivity"))
time.sleep(0.5)
a.end()


def more_to_do(client, number):
    """The main conversation hands the idle sub-agent another task, one that needs a yes."""
    s.model.reply(agent(f"f{number}", "followup_task", {"target": "helper", "message": "Write it down"}), when=of(main))
    s.model.reply(agent(f"v{number}", "wait_agent", {"timeout_ms": 60000}), when=of(main))
    s.model.reply(message("It wrote it down", f"u{number}"), when=of(main))
    s.model.reply(custom(f"x{number}", "exec", 'text(await tools.exec_command({cmd: "echo hello > hello.txt"}));'),
                  when=not_of(main))
    s.model.reply(message("Written", f"g{number}"), when=not_of(main))
    mark = client.mark()
    s.say(client, main, "give it more to do", wait=False)
    return mark


b = s.join("b1", path)
resume(b, main)
mark = more_to_do(b, 2)
waits = b.until("thread/status/changed", mark, where=lambda p: (
    p["threadId"] == sub and "waitingOnApproval" in p["status"].get("activeFlags", ())))
s.check("whoever took up the main conversation alone hears that the sub-agent waits for a yes, and is not asked",
        bool(waits) and not b.question(2))
s.same("whoever took up the main conversation alone hears nothing else of the sub-agent",
       set(heard(b, sub, mark)), {"thread/status/changed"})
resume(b, sub)
question = b.question()
s.check("a client is asked once it has taken up the sub-agent too",
        bool(question) and question["params"]["threadId"] == sub)
b.answer(question, YES)
s.same("the main conversation comes to its end", ended(b, main, mark), "completed")
time.sleep(0.5)
b.end()

s.step("the same, but the idle sub-agent was taken up too before it got more to do")
c = s.join("c1", path)
resume(c, main)
resume(c, sub)
mark = more_to_do(c, 3)
question = c.question()
s.check("the request of a sub-agent that was taken up while idle comes by itself",
        bool(question) and question["params"]["threadId"] == sub)
c.answer(question, YES)
s.same("the main conversation comes to its end", ended(c, main, mark), "completed")
c.end()
s.model.clear()

s.step("a stop with an empty id while nothing runs, and turn/start right behind it")
a = s.join("a2", path)
th = s.thread(a)
stops, ends = [], []
for n in range(8):
    s.model.reply(message("fine", f"e{n}"))
    since = a.mark()
    first = post(a, "turn/interrupt", {"threadId": th, "turnId": ""})
    second = post(a, "turn/start", {"threadId": th, "input": text("go on")})
    stops.append(answer(a, first))
    answer(a, second)
    ends.append(ended(a, th, since))
s.same("a stop with an empty id is taken though nothing runs", stops, [{}] * 8)
s.same("a stop while nothing runs does not end a turn that begins right behind it", ends, ["completed"] * 8)

s.step("a stop while a review runs")
for words in (["init", "-q"], ["config", "user.email", "lab@example.com"], ["config", "user.name", "lab"],
              ["commit", "-q", "--allow-empty", "-m", "first"]):
    subprocess.run(["git", *words], check=True)
with open("new.py", "w", encoding="utf-8") as file:
    file.write("print(1/0)\n")
for way in ("an empty id", "the id review/start answered", "the id in turn/started"):
    s.model.reply(slow("r1", 100))
    since = a.mark()
    turn = ask(a, "review/start", {"threadId": th, "target": {"type": "uncommittedChanges"}})["turn"]["id"]
    begun = a.until("turn/started", since, where=lambda p: p["threadId"] == th)["params"]["turn"]["id"]
    a.until("item/started", since, where=lambda p: p["item"]["type"] == "agentMessage")
    stop_id = {"an empty id": "", "the id review/start answered": turn}.get(way, begun)
    got = ask(a, "turn/interrupt", {"threadId": th, "turnId": stop_id})
    end = ended(a, th, since)
    if stop_id == turn:
        s.check(f"a stop of a review with {way} is refused in the words the app knows",
                "expected active turn" in got.get("message", "") and end == "completed")
    else:
        s.same(f"a stop of a review with {way} ends it", [got, end], [{}, "interrupted"])
    time.sleep(0.3)
    s.check("turn/started of a review has an id of its own, turn/completed the answered one",
            begun != turn and [p["turn"]["id"] for p in s.named(a, since, "turn/completed")] == [turn])
    s.same("the history has the start and the end of a review, and its words", kept(a, th),
           [(end, ["enteredReviewMode", "exitedReviewMode", "agentMessage"])])
    s.model.clear()
a.end()

s.step("two levels of sub-agents")
a = s.join("a5", path)
main = s.thread(a, **SMART)


def of_outer(body):
    return thread_of(body) != main and "TASK-ONE" in str(body["input"])


def of_inner(body):
    return thread_of(body) != main and "TASK-ONE" not in str(body["input"])


s.model.reply(agent("s5", "spawn_agent", {"task_name": "outer", "message": "TASK-ONE", "fork_turns": "none"}),
              when=of(main))
s.model.reply(agent("w5", "wait_agent", {"timeout_ms": 60000}), when=of(main))
s.model.reply(message("Both are done", "t5"), when=of(main))
s.model.reply(agent("s6", "spawn_agent", {"task_name": "inner", "message": "TASK-TWO", "fork_turns": "none"}),
              when=of_outer)
s.model.reply(agent("w6", "wait_agent", {"timeout_ms": 60000}), when=of_outer)
s.model.reply(message("The inner one is done", "o5"), when=of_outer)
s.model.reply(custom("x5", "exec", 'text(await tools.exec_command({cmd: "echo deep > deep.txt"}));'), when=of_inner)
s.model.reply(message("Deep down", "n5"), when=of_inner)
since, _ = s.say(a, main, "go deep", wait=False)
question = a.question()
inner = question["params"]["threadId"]
outer = next(i["agentThreadId"] for i in s.items(a, since, "subAgentActivity") if i["agentThreadId"] != inner)
names = {main: "main", outer: "outer", inner: "inner"}
s.check("the request of the second level comes to the client that began the main one", inner not in (main, outer))
s.same("each sub-agent is named by the one that started it",
       [(names[p["threadId"]], p["item"]["agentPath"], names[p["item"]["agentThreadId"]])
        for p in s.named(a, since, "item/completed") if p["item"]["type"] == "subAgentActivity"],
       [("main", "/root/outer", "outer"), ("outer", "/root/outer/inner", "inner")])
s.same("ancestorThreadId lists both levels, parentThreadId the first alone",
       [listed(a, names, parentThreadId=main), listed(a, names, ancestorThreadId=main)],
       [[("outer", "active")], [("inner", "active"), ("outer", "active")]])
a.end()
b = s.join("b5", path)
for th in (main, outer):
    resume(b, th)
    s.check(f"another client that has taken up no more than the {names[th]} one is not asked", not b.question(2))
resume(b, inner)
question = b.question()
s.check("another client is asked once it has taken up the inner one", bool(question))
b.answer(question, YES)
s.same("the main conversation comes to its end", ended(b, main), "completed")
b.end()
s.model.clear()

s.step("a sub-agent is stopped while the main conversation waits for it")
a = s.join("a6", path)
for way in ("its id", "an empty id"):
    main = s.thread(a, **SMART)
    s.model.reply(agent("s7", "spawn_agent", {"task_name": "talker", "message": "Talk", "fork_turns": "none"}),
                  when=of(main))
    s.model.reply(agent("w7", "wait_agent", {"timeout_ms": 10000}), when=of(main))  # the least it takes
    s.model.reply(message("I stopped waiting", "t7"), when=of(main))
    s.model.reply(slow("n7", 200), when=not_of(main))
    since, _ = s.say(a, main, "let it talk", wait=False)
    begun = a.until("turn/started", since, where=lambda p: p["threadId"] != main)["params"]
    sub = begun["threadId"]
    a.until("item/started", since, where=lambda p: p["item"]["type"] == "collabAgentToolCall")
    a.until("item/agentMessage/delta", since, where=lambda p: p["threadId"] == sub)
    mark = a.mark()
    got = ask(a, "turn/interrupt", {"threadId": sub, "turnId": begun["turn"]["id"] if way == "its id" else ""})
    s.same(f"a stop of a sub-agent with {way} ends its turn", [got, ended(a, sub, mark)], [{}, "interrupted"])
    time.sleep(1.5)
    s.same("the main conversation runs on when its sub-agent is stopped, and hears nothing of it",
           heard(a, main, mark), [])
    if way == "its id":
        s.same("the main conversation goes on once its own wait is over", ended(a, main, mark), "completed")
    else:
        got = ask(a, "turn/interrupt", {"threadId": main, "turnId": ""})
        s.same("the main conversation needs a stop of its own", [got, ended(a, main, mark)], [{}, "interrupted"])
    s.model.clear()
a.end()

s.step("at the very moment a turn ends: tried again and again until the page is wrong")
a = s.join("a7", path)
wrong = False
until = time.monotonic() + 20
for n in range(80):
    th = s.thread(a)
    b = s.join(f"b7-{n}", path)
    s.model.reply(message("short", f"q{n}"))
    since, _ = s.say(a, th, "go", wait=False)
    a.until("item/completed", since, where=lambda p: p["item"]["type"] == "agentMessage")
    time.sleep(n % 8 * 0.003)
    page = resume(b, th)["initialTurnsPage"]["data"][0]
    wrong = ended(a, th, since) == "completed" and page["status"] == "interrupted"
    if wrong or time.monotonic() > until:
        break
    b.end()
s.show("a page called the completed turn interrupted", wrong)
s.check("a completed turn that a page calls interrupted has no end there", not wrong or page["completedAt"] is None)
s.same("a completed turn that a page calls interrupted is completed a moment later",
       kept(b if wrong else a, th)[0][0], "completed")
a.end(), b.end()

s.step("a hook refuses what the user says")
with open("/home/lab/prompt_hook.py", "w", encoding="utf-8") as file:
    file.write('''import json, sys
words = json.load(sys.stdin)["prompt"]
if "exit code" in words:
    print("Not here, please.", file=sys.stderr)
    sys.exit(2)
if "decision" in words:
    print(json.dumps({"decision": "block", "reason": "Not here, please."}))
''')
os.makedirs("/etc/codex", exist_ok=True)
with open("/etc/codex/requirements.toml", "w", encoding="utf-8") as file:
    file.write('[[hooks.UserPromptSubmit]]\n[[hooks.UserPromptSubmit.hooks]]\ntype = "command"\n'
               'command = "python3 -B /home/lab/prompt_hook.py"\n')
h = s.app("h")  # one of its own: the others began without the hook
th = s.thread(h)
s.model.reply(message("hello", "p0"))
s.say(h, th, "hello", clientUserMessageId="mine-0")


def judge(since, asked, read):
    """What became of the refused words; `read` are the messages of this turn that went through."""
    runs = [p["run"] for p in s.named(h, since, "hook/completed")]
    s.same("hook/completed has the reason a message was refused for",
           [(run["eventName"], run["entries"]) for run in runs if run["status"] == "blocked"],
           [("userPromptSubmit", [{"kind": "feedback", "text": "Not here, please."}])])
    s.same("a turn whose message was refused ends as if all went well",
           [(p["turn"]["status"], p["turn"]["error"]) for p in s.named(h, since, "turn/completed")],
           [("completed", None)])
    s.same("no item has the refused words",
           [i["clientId"] for i in s.items(h, since, "userMessage", "item/started")], read)
    s.same("the history does not have the refused words", kept(h, th), [("completed", read)])
    s.same("the model is not asked about the refused words", len(s.model.asked) - asked, len(read))


for way in ("exit code", "decision"):
    since, asked = h.mark(), len(s.model.asked)
    got = ask(h, "turn/start", {
        "threadId": th, "clientUserMessageId": f"refused-{way}", "input": text(f"refused by {way}")})
    s.check(f"refused by {way}: turn/start is answered with a turn all the same", "turn" in got)
    ended(h, th, since)
    time.sleep(0.3)
    judge(since, asked, [])
for method in ("turn/steer", "turn/start"):
    s.model.reply(slow("p1"))
    s.model.reply(message("after it", "p2"))
    since, asked = h.mark(), len(s.model.asked)
    turn = ask(h, "turn/start", {
        "threadId": th, "clientUserMessageId": "fine", "input": text("a long answer")})["turn"]["id"]
    h.until("item/agentMessage/delta", since)
    more = {"expectedTurnId": turn} if method == "turn/steer" else {}
    got = ask(h, method, {
        "threadId": th, "clientUserMessageId": "refused-in-between", "input": text("refused by exit code"), **more})
    s.same(f"refused while the model speaks, {method} is answered with the same turn",
           got.get("turnId") or got["turn"]["id"], turn)
    ended(h, th, since)
    time.sleep(0.3)
    judge(since, asked, ["fine"])
    s.model.clear()
s.model.reply(message("fine", "p3"))
s.say(h, th, "go on")
s.check("the model never hears of the refused words, nor of the reason",
        not any(words in str(s.asked()["input"]) for words in ("refused", "Not here")))
s.end()
