"""What the app does to a conversation over the account's own line, whoever has it open: a name, the archive and back,
the end of it. Who hears of that, whether the list has it at once, and the words that something is refused in.

Relied on by crates/cm-daemon/src/codex/titles.rs, crates/cm-daemon/src/codex/removal.rs,
crates/cm-chat/src/codex/ending.rs, crates/cm-daemon/src/chat/codex/lines.rs
"""
from bed.events import call, message
from bed.scene import Scene

ASKED = {"limit": 100, "sortKey": "created_at", "modelProviders": [], "useStateDbOnly": True,
         "sourceKinds": ["cli", "vscode", "exec", "appServer", "unknown"]}
NEVER_THERE = "01a2a349-c3c7-78f2-82f0-ce4f381b2391"
LONGEST = "登" * 200

s = Scene("naming", model="gpt-5.5")
_, path = s.server()
talks, line = s.join("talks", path), s.join("line", path)


def begin(words):
    s.model.reply(message("fine", f"m-{words}"))
    thread = s.thread(talks)
    s.say(talks, thread, words)
    return thread


def work(thread, seconds):
    """Has a command run in it, which it waits for."""
    s.model.reply(call("c1", "exec_command", {"cmd": f"sleep {seconds}", "yield_time_ms": 25000}))
    since, turn = s.say(talks, thread, "work", wait=False)
    talks.until("item/started", since, where=lambda p: p["item"]["type"] == "commandExecution")
    return turn


def ask(method, thread, **more):
    """What the app takes an answer for: of what is refused the words alone tell (`ending.rs`)."""
    answer = line.ask(method, {"threadId": thread, **more})
    if "error" not in answer:
        return "done"
    said = answer["error"]["message"]
    if said.startswith("session ") and " is archived" in said:
        return "archived"
    if said.startswith("thread not loaded: ") or (said.startswith("no ") and "rollout found for thread id" in said):
        return "missing"
    return "needed" if "forked history still references it" in said else said


def row(thread, archived=False):
    found = line.result("thread/list", {**ASKED, "includedThreadIds": [thread], "archived": archived})["data"]
    return found[0] if found else None


def name(thread, archived=False):
    return (row(thread, archived) or {}).get("name")


def hears(client, method, thread, since):
    """What a client is told of the conversation under this name, or None."""
    told = client.until(method, since, where=lambda p: p["threadId"] == thread)
    return told and told["params"]


def is_at_work(thread):
    return line.result("thread/read", {"threadId": thread})["thread"]["status"]["type"] == "active"


s.step("a name")
one = begin("Fix the login page")
s.same("one that nobody named has no name", name(one), None)
since = line.mark()
talks.result("thread/name/set", {"threadId": one, "name": "By somebody else"})
s.check("the line hears of a name somebody else gives", hears(line, "thread/name/updated", one, since))
since = talks.mark()
s.same("one of two hundred letters is taken, and the list has them all",
       [ask("thread/name/set", one, name=LONGEST), name(one)], ["done", LONGEST])
told = hears(talks, "thread/name/updated", one, since)
s.same("whoever has it open hears it", told and told["threadName"], LONGEST)
opened = line.result("thread/resume", {"threadId": one, "excludeTurns": True})["thread"]
s.same("whoever takes it up is told it, and what was said first", [opened["name"], opened["preview"]],
       [LONGEST, "Fix the login page"])

s.step("the archive")
since = line.mark()
s.same("it can be archived", ask("thread/archive", one), "done")
s.check("that is told", hears(line, "thread/archived", one, since))
s.same("it is among the archived ones alone, by its name", [row(one), name(one, True)], [None, LONGEST])
s.check("it can be read there, and nothing goes on in it", not is_at_work(one))
s.same("whoever wants to go on hears where it is", [ask("thread/resume", one), ask("thread/fork", one)],
       ["archived", "archived"])
s.same("to archive it again is refused as if it were not there", ask("thread/archive", one), "missing")
since = line.mark()
s.same("it can be brought back", ask("thread/unarchive", one), "done")
s.check("that is told", hears(line, "thread/unarchived", one, since))
s.same("it is in the list again, by its name", [name(one), row(one, True)], [LONGEST, None])
s.same("to bring it back again is refused as if it were not there", ask("thread/unarchive", one), "missing")
s.same("it can be named though nobody opened it since", [ask("thread/name/set", one, name="Sign in"), name(one)],
       ["done", "Sign in"])

s.step("over and over, with another at work beside it")
two = begin("Another")
work(two, 60)
late = 0
for number in range(10):
    for thread in (one, two):
        ask("thread/name/set", thread, name=f"name {number}")
        late += name(thread) != f"name {number}"
for _ in range(4):
    ask("thread/archive", one)
    late += row(one) is not None or row(one, True) is None
    ask("thread/unarchive", one)
    late += row(one) is None or row(one, True) is not None
s.same("whatever is changed is in the list as soon as that is answered", late, 0)

s.step("deleted at work")
s.same("a turn that goes on can be told", [is_at_work(two), is_at_work(one)], [True, False])
since, since_line = talks.mark(), line.mark()
s.same("it can be deleted all the same", ask("thread/delete", two), "done")
s.check("everybody hears that it is gone",
        hears(talks, "thread/deleted", two, since) and hears(line, "thread/deleted", two, since_line))
s.same("it is in no list", [row(two), row(two, True)], [None, None])

s.step("one that another was forked from")
fork = line.result("thread/fork", {"threadId": one, "excludeTurns": True})["thread"]["id"]
s.same("it is needed, so it cannot be deleted", ask("thread/delete", one), "needed")
s.same("it can be archived, and is needed there too", [ask("thread/archive", one), ask("thread/delete", one)],
       ["done", "needed"])
s.same("once the fork is gone it can", [ask("thread/delete", fork), ask("thread/delete", one)], ["done", "done"])

s.step("what is not there")
for title, thread in (("deleted", one), ("never there", NEVER_THERE)):
    said = {method: ask(method, thread) for method in (
        "thread/read", "thread/resume", "thread/fork", "thread/turns/list", "thread/archive", "thread/unarchive",
        "thread/delete")}
    s.same(f"everything says so of one that was {title}", said, dict.fromkeys(said, "missing"))
s.end()
