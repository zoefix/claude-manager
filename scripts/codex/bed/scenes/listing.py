"""The list of conversations, asked for as the app asks for it: which are in it, what a row says and when that changes,
which news tell of it, its pages, and some of them by their ids.

Relied on by crates/cm-daemon/src/codex/threads.rs, crates/cm-daemon/src/codex/keeper.rs,
crates/cm-daemon/src/codex/kept/mod.rs, crates/cm-daemon/src/chat/codex/ask.rs
"""
import glob
import os
import signal
import subprocess
import time
import uuid

from bed.client import until
from bed.events import call, message
from bed.model import thread_of
from bed.scene import CODEX_HOME, WORK, Scene
from bed.terminal import Terminal

ASKED = {"limit": 100, "sortKey": "created_at", "modelProviders": [], "useStateDbOnly": True,
         "sourceKinds": ["cli", "vscode", "exec", "appServer", "unknown"]}
WORDS = "Fix the login page\nand the tests"
SECOND = 1.1  # times are whole ones

s = Scene("listing", model="gpt-5.5")
server, path = s.server()
talks, line = s.join("talks", path), s.join("line", path)


def rows(client=None, **params):
    """The app's own list: it leaves out what is part of another conversation, or kept nowhere."""
    page = (client or line).result("thread/list", {**ASKED, "archived": False, **params})
    others = ("parentThreadId", "attachedToThreadId", "ephemeral")
    return {row["id"]: row for row in page["data"] if not any(row.get(key) for key in others)}


def soon(find):
    """What `find` gives, once it is anything: the news come a moment before the list is right."""
    until(find)
    return find()


def row(thread, so=bool):
    """Its row, once that is there and as it is to be."""
    def find():
        found = rows().get(thread)
        return found if found and so(found) else None
    return soon(find)


def told(thread, method, since, status=None):
    """Whether the account's line hears this of a conversation, with the id where the app looks for it."""
    def is_it(params):
        found = params.get("threadId") or (params.get("thread") or {}).get("id")
        return found == thread and (status is None or params["status"]["type"] == status)
    return line.until(method, since, where=is_it) is not None


def reply(words="fine", **how):
    s.model.reply(message(words, f"m{len(s.model.asked)}"), **how)


s.step("a conversation begins")
since = line.mark()
first = s.thread(talks)
s.check("that is told", told(first, "thread/started", since))
s.check("it is not listed before anybody spoke in it", first not in rows())
s.model.reply(call("c1", "exec_command", {"cmd": "sleep 60", "yield_time_ms": 25000}))
_, turn = s.say(talks, first, WORDS, wait=False)
s.check("it is told that a turn begins", told(first, "thread/status/changed", since, "active"))
begun = row(first)
s.check("it is listed while its first turn goes on", begun)
s.same("its row has the first message, the folder, and no name", [begun["preview"], begun["cwd"], begun["name"]],
       [WORDS, WORK, None])
s.check("and when it was, in seconds", all(isinstance(begun[key], int) and abs(begun[key] - time.time()) < 60
                                           for key in ("createdAt", "recencyAt", "updatedAt")))

s.step("when anybody spoke in it last, and when it changed last")
time.sleep(SECOND)
talks.result("turn/interrupt", {"threadId": first, "turnId": turn})
s.check("it is told that the turn is over", told(first, "thread/status/changed", since, "idle"))
over = row(first, lambda now: now["updatedAt"] > begun["updatedAt"])
s.check("the end of a turn is a change", over)
time.sleep(SECOND)
talks.result("thread/name/set", {"threadId": first, "name": "Sign in"})
other = s.join("other", path)
other.result("thread/resume", {"threadId": first, "excludeTurns": True})
talks.result("thread/archive", {"threadId": first})
talks.result("thread/unarchive", {"threadId": first})
named = row(first, lambda now: now["name"] == "Sign in")
s.same("neither that, a name, somebody who takes it up nor the archive is speaking",
       [over["recencyAt"], named["recencyAt"]], [begun["recencyAt"]] * 2)
talks.result("thread/resume", {"threadId": first, "excludeTurns": True})
reply()
_, again = s.say(talks, first, "again")
spoken = row(first, lambda now: now["recencyAt"] > begun["recencyAt"])
s.check("a turn more is", spoken)
time.sleep(SECOND)
talks.result("thread/revert", {"threadId": first, "beforeTurnId": again["id"]})
back = row(first, lambda now: now["updatedAt"] > spoken["updatedAt"])
s.same("to take a turn back is a change, and no speaking", back and back["recencyAt"], spoken["recencyAt"])

s.step("what is no conversation of the person's")
nowhere = s.thread(talks, ephemeral=True)
reply()
s.say(talks, nowhere, "kept nowhere")
fork = talks.result("thread/fork", {"threadId": first, "excludeTurns": True, "beforeTurnId": turn})["thread"]
s.same("a fork from before the first message has no words", fork["preview"], "")
main = s.thread(talks, model="gpt-6.2-sol")
its, others = (lambda body: thread_of(body) == main), (lambda body: thread_of(body) != main)
s.model.reply(call("s1", "spawn_agent", {"task_name": "helper", "message": "run it", "fork_turns": "none"},
                   namespace="collaboration"), when=its)
reply(when=others)
s.model.reply(call("s2", "wait_agent", {"timeout_ms": 10000}, namespace="collaboration"), when=its)
reply(when=its)
since_talks, _ = s.say(talks, main, "use a helper")
helper = s.items(talks, since_talks, "subAgentActivity")[0]["agentThreadId"]
s.check("one with a helper is listed", row(main))
s.same("the helper, one kept nowhere and such a fork are not", [name for name, thread in (
    ("the helper", helper), ("one kept nowhere", nowhere), ("the fork", fork["id"])) if thread in rows()], [])

s.step("the official programs")
s.model.clear()


def is_headless(words):
    """Whether the list calls the one that began with these words the work of `codex exec`."""
    found = soon(lambda: [found for found in rows().values() if found["preview"] == words])
    return [each["source"] == "exec" for each in found]


reply()
program = subprocess.Popen(["codex", "exec", "--json", "--skip-git-repo-check", "count to three"], text=True,
                           stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
s.check("`codex exec` runs", any("turn.completed" in said for said in program.stdout))
s.same("one that it ran is listed, and called so", is_headless("count to three"), [True])
program.kill()  # it would look for updates of its plugins until that fails
reply()
screen = Terminal("--no-alt-screen")
screen.settle()
screen.type("from the terminal")
s.same("one in the terminal is listed, and not called so", is_headless("from the terminal"), [False])
os.kill(screen.pid, signal.SIGKILL)
s.configure(more="""
[model_providers.second]
name = "second"
base_url = "http://127.0.0.1:1/v1"
wire_api = "responses"
""")
second = s.app("second", args=("-c", 'model_provider="second"'))
s.same("those of every model provider are listed, whichever is set", sorted(rows(second)), sorted(rows()))
second.end()

s.step("two at a time, and somebody speaks in the last one after the first two came")
every, seen, cursor = sorted(rows()), [], None
while not seen or cursor:
    page = line.result("thread/list", {**ASKED, "limit": 2, "cursor": cursor})
    seen += [found["id"] for found in page["data"]]
    if cursor is None:
        reply()
        s.say(talks, first, "meanwhile")
    cursor = page["nextCursor"]
s.same("each comes once", sorted(seen), every)

s.step("some by their ids")
talks.result("thread/archive", {"threadId": main})
some = {"includedThreadIds": [first, main, str(uuid.uuid4())]}
s.same("an archived one is among the archived alone, and one that is not there keeps none back",
       [list(rows(**some)), list(rows(**some, archived=True))], [[first], [main]])
hundred = [first, *(str(uuid.uuid4()) for _ in range(99))]
s.same("a hundred can be asked for at once", list(rows(includedThreadIds=hundred)), [first])

s.step("Codex lost its own list")
for client in (talks, other, line):
    client.end()
server.terminate(), server.wait()
for file in glob.glob(f"{CODEX_HOME}/*.sqlite*"):
    os.remove(file)
_, path = s.server()
line = s.join("again", path)
s.check("it makes it anew from what it has on the disk", soon(lambda: sorted(rows()) == sorted({*every} - {main})))
s.end()
