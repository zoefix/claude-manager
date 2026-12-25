"""A hook sees every command before anybody is asked about it, and can stop or change it. The person's own run too.

Relied on by crates/cm-chat/src/codex/usage/blocked.rs, crates/cm-chat/src/codex/conversation/lines.rs,
crates/cm-instance/src/codex/settings.rs, crates/cm-instance/src/builds/guard.py
"""
from collections import namedtuple
import json
import os

from bed.events import call, custom, message, patch
from bed.hook import NOTES, REASON
from bed.model import thread_of
from bed.scene import Scene

Ran = namedtuple("Ran", "hooks items asked told order")
s = Scene("hooks", model="gpt-5.5")
os.makedirs("/etc/codex", exist_ok=True)
os.makedirs("sub", exist_ok=True)


def handler(name, command=None, matcher="Bash", **more):
    fields = {"type": "command", "command": command or f"python3 -B /bed/bed/hook.py {name}", **more}
    lines = ["[[hooks.PreToolUse]]", f"matcher = {json.dumps(matcher)}", "[[hooks.PreToolUse.hooks]]"]
    return "\n".join(lines + [f"{key} = {json.dumps(value)}" for key, value in fields.items()]) + "\n"


def managed(*lines, file="requirements.toml"):
    with open(f"/etc/codex/{file}", "w", encoding="utf-8") as out:
        out.write("\n".join(lines))


def came_by():
    """Whose hooks ran since the last look."""
    if not os.path.exists(NOTES):
        return []
    with open(NOTES, encoding="utf-8") as file:
        found = [json.loads(line)["hook"] for line in file]
    os.remove(NOTES)
    return sorted(found)


def told():
    """The last tool answer the model got."""
    last = [i for i in s.asked()["input"] if i.get("type", "").endswith("call_output")][-1]["output"]
    return last if isinstance(last, str) else " ".join(p.get("text", "") for p in last)


def run(client, thread, command, program=False, answers=(), **more):
    """One turn with one command, called by the model itself or by its program."""
    if program:
        s.model.reply(custom("x1", "exec", f"text(await tools.exec_command({{cmd: {json.dumps(command)}}}));"))
    else:
        s.model.reply(call("c1", "exec_command", {"cmd": command, **more}))
    s.model.reply(message("fine", "m1"))
    since, asked, _ = s.drive(client, thread, "go", answers)
    s.model.clear()
    order = [n["method"] for n in client.notes[since:]
             if n["method"].startswith("hook/") or n["method"].endswith("/requestApproval")
             or n["params"].get("item", {}).get("type") == "commandExecution"]
    hooks = [p["run"] for p in s.named(client, since, "hook/completed")]
    return Ran(hooks, s.items(client, since, "commandExecution"), asked, told(), order)


def reasons(hook):
    return [(e["kind"], e["text"]) for e in hook["entries"]]


s.step("commands the model calls itself")
managed(handler("managed", timeout=3, statusMessage="Checking"))
a = s.app("a")
th = s.thread(a)
BEFORE = ["hook/started", "hook/completed", "item/started", "item/completed"]
s.same("a hook has run before the command's item begins", run(a, th, "echo hello").order, BEFORE)
ran = run(a, th, "echo say-deny")
s.same("one that it stops has no item", ran.items, [])
s.same("only the hook's end tells of it: which call it was, and why",
       [(h["eventName"], h["status"], h["id"].rsplit(":", 1)[1], reasons(h)) for h in ran.hooks],
       [("preToolUse", "blocked", "c1", [("feedback", REASON)])])
s.check("the model hears why", REASON.rstrip(".") in ran.told)
page = a.result("thread/turns/list", {"threadId": th, "limit": 1, "itemsView": "full"})["data"]
s.same("the history has nothing of it", [i["type"] for i in page[0]["items"]], ["userMessage", "agentMessage"])
ran = run(a, th, "pwd; echo say-rewrite", workdir="/home/lab/work/sub")
s.same("one that it changes runs as changed, where the model wanted it",
       [(i["command"], i["aggregatedOutput"]) for i in ran.items],
       [("/bin/bash -lc 'echo wrapped; pwd; echo say-rewrite'", "wrapped\n/home/lab/work/sub\nsay-rewrite\n")])
STOPS = ("say-block", "say-exit-2")
OTHERS = ("say-rewrite", "say-ask", "say-exit-1", "say-exit-2-silent", "say-words", "say-context", "say-slow")
odd = []
for word in STOPS + OTHERS:
    ran = run(a, th, "echo " + word)
    is_stopped = word in STOPS
    if (not ran.items, [h["status"] == "blocked" for h in ran.hooks]) != (is_stopped, [is_stopped]):
        odd.append((word, ran.hooks))
s.same("whatever a hook answers, it is told as blocked just when the command did not run", odd, [])

s.step("commands of the model's program")
b = s.app("b")
pr = s.thread(b, model="gpt-6.2-sol")
s.same("a hook has run before the command's item begins", run(b, pr, "echo hello", program=True).order, BEFORE)
ran = run(b, pr, "echo say-deny", program=True)
s.same("one that it stops is told in the same way, by the id its item would have",
       [(h["status"], h["id"].rsplit(":", 1)[1][:5], reasons(h)) for h in ran.hooks],
       [("blocked", "exec-", [("feedback", REASON)])])
s.check("it has no item, and the program hears why", not ran.items and REASON.rstrip(".") in ran.told)
ran = run(b, pr, "echo say-rewrite", program=True)
s.same("one that it changes runs as changed", [i["aggregatedOutput"] for i in ran.items], ["wrapped\nsay-rewrite\n"])

s.step("where the person is asked")
ask = s.thread(a, approvalPolicy="untrusted", sandbox="read-only",
               config={"shell_environment_policy.set": {"CM_TEST": "1"}})
ran = run(a, ask, "echo say-deny", answers=[{"decision": "accept"}])
s.same("nobody is asked about a command that a hook stops", (ran.order, ran.asked), (BEFORE[:2], []))
ran = run(a, ask, "echo say-rewrite", answers=[{"decision": "accept"}])
s.same("the person is asked after the hook",
       ran.order, BEFORE[:3] + ["item/commandExecution/requestApproval"] + BEFORE[3:])
s.same("and about the command as changed",
       [q["params"]["command"] for q in ran.asked], ["/bin/bash -lc 'echo wrapped; echo say-rewrite'"])
a.end(), b.end()

# For the sample: which tools come by, and under which name.
for matcher in ("Bash|apply_patch", "^Ba.*", "exec_command", "Edit"):
    managed(handler("some", matcher=matcher))
    a = s.app("match")
    th = s.thread(a)
    s.model.reply(call("t0", "exec_command", {"cmd": "echo hi"}))
    s.model.reply(patch("t9", "*** Begin Patch\n*** Add File: b.txt\n+one\n*** End Patch\n"))
    s.model.reply(message("done", "m0"))
    s.say(a, th, "a command and a file")
    os.remove("b.txt")
    a.end()
managed(handler("all", matcher="*"))
s.configure(more="""[tools.update_plan]
enabled = true
[mcp_servers.notes]
command = "python3"
args = ["-B", "/bed/bed/mcp_server.py"]
""")
a = s.app("tools")
th = s.thread(a)
s.model.reply(call("t1", "exec_command", {
    "cmd": "cat", "workdir": "/home/lab/work/sub", "tty": True, "yield_time_ms": 300}))
s.model.reply(message("open", "m1"))
s.say(a, th, "open a terminal")
session = next(word for word in told().split() if word.isdigit() and int(word) > 999)
s.model.reply(call("t2", "write_stdin", {"session_id": int(session), "chars": "echo say-deny\n", "yield_time_ms": 300}))
s.model.reply(patch("t3", "*** Begin Patch\n*** Add File: a.txt\n+one\n*** End Patch\n"))
s.model.reply(call("t4", "update_plan", {"plan": [{"step": "one", "status": "pending"}]}))
s.model.reply(message("done", "m2"))
s.say(a, th, "type into it, change a file, make a plan")
pr = s.thread(a, model="gpt-6.2-sol")
s.model.reply(custom("x1", "exec", 'text(JSON.stringify(await tools.mcp__notes__look({name: "one"})));'))
s.model.reply(call("s1", "spawn_agent", {"task_name": "helper", "message": "run it", "fork_turns": "none"},
                   namespace="collaboration"), when=lambda body: thread_of(body) == pr)
s.model.reply(custom("x2", "exec", 'text(await tools.exec_command({cmd: "echo from the helper"}));'),
              when=lambda body: thread_of(body) != pr)
s.model.reply(message("helped", "m3"), when=lambda body: thread_of(body) != pr)
s.model.reply(call("s2", "wait_agent", {"timeout_ms": 10000}, namespace="collaboration"),
              when=lambda body: thread_of(body) == pr)
s.model.reply(message("done", "m4"), when=lambda body: thread_of(body) == pr)
s.say(a, pr, "a tool, and a helper")
s.model.clear()
a.end()

s.step("the person's own hook in config.toml, next to the machine's")
managed(handler("managed"))
s.configure(more=handler("user"))
a = s.app("user")
th = s.thread(a)
came_by()
run(a, th, "echo hello")
s.same("it does not run before they trust it", came_by(), ["managed"])
own = a.result("hooks/list", {"cwds": ["/home/lab/work"]})["data"][0]["hooks"][1]
a.result("config/batchWrite", {"edits": [{"keyPath": "hooks.state", "mergeStrategy": "upsert", "value": {
    own["key"]: {"trusted_hash": own["currentHash"]}}}], "reloadUserConfig": True})
run(a, th, "echo hello")
s.same("once they do, both run", came_by(), ["managed", "user"])
run(a, s.thread(a), "echo hello")
s.same("in a new conversation too", came_by(), ["managed", "user"])
a.end()
# For the sample: the machine's alone, then none of the machine's.
managed("allow_managed_hooks_only = true", handler("managed"))
a = s.app("only")
old = s.thread(a)
run(a, old, "echo hello")
managed()
run(a, s.thread(a), "echo hello")
run(a, old, "echo hello")
a.end()
s.configure()

s.step("a hook that cannot do its work")
BROKEN = (("without its program", handler("none", "/etc/codex/none"), ("failed", ["error"], 1)),
          ("without its program, set to stop the command then", handler("none", "/etc/codex/none", onFailure="block"),
           ("blocked", ["error", "feedback"], 0)),
          ("too slow, set to stop the command then", handler("managed", timeout=1, onFailure="block"),
           ("blocked", ["error", "feedback"], 0)))
for title, hook, wanted in BROKEN:
    managed(hook)
    a = s.app("broken")
    ran = run(a, s.thread(a), "echo say-slow")
    s.same(f"{title}: how it ended, what is told of it, and whether the command ran",
           (ran.hooks[0]["status"], [e["kind"] for e in ran.hooks[0]["entries"]], len(ran.items)), wanted)
    a.end()

# For the sample: a hook in the machine's config.toml, then words for the model in requirements.toml.
os.remove("/etc/codex/requirements.toml")
managed(handler("system"), file="config.toml")
a = s.app("system")
run(a, s.thread(a), "echo say-deny")
a.result("hooks/list", {"cwds": ["/home/lab/work"]})
a.end()
os.remove("/etc/codex/config.toml")
managed('additional_developer_instructions = "MANAGED-WORDS one"')
a = s.app("words")
th = s.thread(a, developerInstructions="CLIENT-WORDS")
s.model.reply(message("ok", "m"))
s.say(a, th, "hi")
a.end()
managed('additional_developer_instructions = "MANAGED-WORDS two"')
a = s.app("words2")
a.result("thread/resume", {"threadId": th, "excludeTurns": True})
s.model.reply(message("ok", "m"))
s.say(a, th, "hi")
a.end()
s.end()
