"""The rule of stop_rule.py with a sub-agent: the stop button ends both conversations, each by itself, and in each only
what its turn waited for.

Relied on by crates/cm-chat/src/codex/conversation/stop.rs, crates/cm-chat/src/codex/waited.rs,
crates/cm-chat/src/codex/conversation/subagents.rs
"""
# alone: eight conversations one after another, too close to the time limit when the processors are busy
import subprocess
import time

from bed.client import until
from bed.events import call, custom, message, reasoning
from bed.model import thread_of
from bed.scene import Scene

s = Scene("engine_stop_subagent", model="gpt-6.2-sol")
_, path = s.server()
a = s.join("a", path)


def waited_for(notes, th, turn):
    """The commands of this turn that are not over and that the model has not left alone yet: see stop_rule.py."""
    state = {}
    for note in notes:
        params = note.get("params") or {}
        if params.get("threadId") != th or params.get("turnId") != turn:
            continue
        item, method = params.get("item") or {}, note["method"]
        if method == "item/commandExecution/terminalInteraction" and params["itemId"] in state:
            state[params["itemId"]] = "waited for"
        elif method == "item/completed" and item["type"] == "commandExecution":
            state.pop(item["id"], None)
        elif method == "item/started" and item["type"] in ("reasoning", "agentMessage"):
            state = {k: "spoken since" if v == "waited for" else v for k, v in state.items()}
        elif method == "item/started" and item["type"] != "userMessage":
            state = {k: "left alone" if v == "spoken since" else v for k, v in state.items()}
            if item["type"] == "commandExecution":
                state[item["id"]] = "waited for"
    return {k for k, v in state.items() if v != "left alone"}


def running():
    lines = subprocess.run(["ps", "-eo", "args"], capture_output=True, text=True).stdout.split("\n")
    return sorted(line.strip() for line in lines if line.strip().startswith("sleep "))


def agent(call_id, name, args):
    return call(call_id, name, args, namespace="collaboration")


def program(call_id, *lines):
    return custom(call_id, "exec", "\n".join(lines))


def command(words, wait=20000):
    return f'await tools.exec_command({{cmd: "{words}", yield_time_ms: {wait}}})'


def start(*replies, first=(), then=None):
    """The main conversation starts a sub-agent, which gives `replies`, and waits for it, or does `then` instead."""
    main = s.thread(a)

    def is_main(body):
        return thread_of(body) == main

    s.model.clear()
    for reply in first:
        s.model.reply(*reply, when=is_main)
    s.model.reply(agent("s1", "spawn_agent", {"task_name": "worker", "message": "Work", "fork_turns": "none"}),
                  when=is_main)
    for reply in then or [[agent("w1", "wait_agent", {"timeout_ms": 3600000})]]:
        s.model.reply(*reply, when=is_main)
    for reply in replies:
        s.model.reply(*reply, when=lambda body: not is_main(body))
    since, _ = s.say(a, main, "go", wait=False)
    begun = a.until("turn/started", since, where=lambda p: p["threadId"] != main)
    return main, begun["params"]["threadId"], since


def turn_of(th, since):
    """The last turn that began there, and whether it is over."""
    turn = [p["turn"]["id"] for p in s.named(a, since, "turn/started") if p["threadId"] == th][-1]
    return turn, any(p["turn"]["id"] == turn for p in s.named(a, since, "turn/completed"))


def stop(main, sub, since):
    """The whole stop button. The main conversation first, so that nothing is left to react to the end of the other."""
    turns, wanted = {}, {}
    for th in (main, sub):
        turns[th], is_over = turn_of(th, since)
        wanted[th] = "completed" if is_over else "interrupted"
        answer = a.ask("turn/interrupt", {"threadId": th, "turnId": turns[th]})
        if is_over:
            s.check("a turn that is over cannot be stopped, in the words the app knows",
                    "no active turn" in answer["error"]["message"])
            s.same("a stop with an empty id is no error when the turn is over",
                   a.ask("turn/interrupt", {"threadId": th, "turnId": ""}).get("result"), {})
    now = {}
    for th in (main, sub):
        ended = a.until("turn/completed", since, where=lambda p: p["turn"]["id"] == turns[th])
        now[th] = ended and ended["params"]["turn"]["status"]
    s.same("each conversation is stopped by itself, but for one that was done", now, wanted)
    for th in (main, sub):
        waited = waited_for(a.notes[since:], th, turns[th])
        for terminal in a.result("thread/backgroundTerminals/list", {"threadId": th})["data"]:
            if terminal["itemId"] in waited:
                a.ask("thread/backgroundTerminals/terminate", {"threadId": th, "processId": terminal["processId"]})


def case(title, main, sub, since, runs, left):
    until(lambda: running() == runs)
    s.same(f"{title}: what runs", running(), runs)
    time.sleep(0.5)
    stop(main, sub, since)
    until(lambda: running() == left)
    time.sleep(0.3)
    s.same(f"{title}: what a stop leaves of it", running(), left)
    for th in (main, sub):
        a.ask("thread/backgroundTerminals/clean", {"threadId": th})
    s.check(f"{title}: at the conversation's end nothing runs", until(lambda: not running()))


s.step("a server, words, then another command")
main, sub, since = start([program("x1", command("sleep 30.1", 300))],
                         [message("the server is up", "m1"), program("y1", command("sleep 30.2"))])
case("a server the sub-agent went on from", main, sub, since, ["sleep 30.1", "sleep 30.2"], left=["sleep 30.1"])

s.step("a long command it looks at again and again")
look = 'await tools.write_stdin({{session_id: load("id"), chars: "", yield_time_ms: {}}});'
main, sub, since = start(
    [program("x2", f'const r = {command("sleep 31.1", 300)};', 'store("id", r.session_id);')],
    [reasoning("still at it", "r2"), program("y2", look.format(5000))],
    [reasoning("and still", "r3"), program("z2", look.format(20000))])
until(lambda: any(i["id"] == "r3" for i in s.items(a, since, "reasoning")))
case("a command it looks at", main, sub, since, ["sleep 31.1"], left=[])

s.step("a long command it only talks about")
main, sub, since = start(
    [program("x3", command("sleep 32.1", 300))],
    [message("this one takes a while as you can see and I will wait for it to be done", "m3", pause=0.4)])
until(lambda: s.named(a, since, "item/agentMessage/delta"))
case("a command it only talks about", main, sub, since, ["sleep 32.1"], left=[])

s.step("two at once from one program")
both = [command(words).replace("await ", "") for words in ("sleep 33.1", "sleep 33.2")]
main, sub, since = start([program("x4", "await Promise.all([", both[0], ",", both[1], "]);")])
case("two at once", main, sub, since, ["sleep 33.1", "sleep 33.2"], left=[])

s.step("a server of the sub-agent's earlier turn")
main, sub, since = start(
    [program("x5", command("sleep 34.1", 300))], [message("the server is up", "m5")],
    [program("y5", command("sleep 34.2"))],
    then=[[agent("w5", "wait_agent", {"timeout_ms": 60000})],
          [agent("f5", "followup_task", {"target": "worker", "message": "Go on"})],
          [agent("v5", "wait_agent", {"timeout_ms": 3600000})]])
until(lambda: len([p for p in s.named(a, since, "turn/started") if p["threadId"] == sub]) == 2)
case("a server of an earlier turn", main, sub, since, ["sleep 34.1", "sleep 34.2"], left=["sleep 34.1"])

s.step("two in a row without a word between them: cannot be told from two at once")
main, sub, since = start([program("x6", command("sleep 35.1", 300))], [program("y6", command("sleep 35.2"))])
case("two in a row", main, sub, since, ["sleep 35.1", "sleep 35.2"], left=[])

s.step("both have a server of their own")
main, sub, since = start(
    [program("x7", command("sleep 36.1", 300))], [message("mine is up", "m7"), program("y7", command("sleep 36.2"))],
    first=[[program("z7", command("sleep 36.9", 300))],
           [message("my server is up", "n7"), program("z8", 'text("on we go")')]])
case("a server each", main, sub, since, ["sleep 36.1", "sleep 36.2", "sleep 36.9"], left=["sleep 36.1", "sleep 36.9"])

s.step("the main conversation is done, only the sub-agent still works")
main, sub, since = start([program("x8", command("sleep 37.1"))], then=[[message("I started it", "n8")]])
a.until("turn/completed", since, where=lambda p: p["threadId"] == main)
case("a sub-agent on its own", main, sub, since, ["sleep 37.1"], left=[])
s.end()
