"""What a stopped turn leaves running and what ends that: stopped at once, later, and with the turn over before its
command is. And what a sandbox leaves in the project when its command is killed.

Relied on by crates/cm-chat/src/codex/conversation/stop.rs, crates/cm-chat/src/codex/conversation/desktop.rs,
crates/cm-chat/src/codex/running/tasks.rs, apps/desktop/guest/codex/leftovers.py
"""
import os
import runpy
import time

from bed.client import until
from bed.events import call, custom, message
from bed.relay import placeholders, project, running
from bed.scene import Scene

# The app's own look at the sandboxes: which folders are theirs, and which of them are in use.
ours = runpy.run_path("/bed/guest/codex/leftovers.py")
# How a command ends that was stopped: with no code of its own, or with that of a signal.
STOPPED = (-1, 137, 143)

s = Scene("stopping", model="gpt-5.5")
_, path = s.server()
a = s.join("a", path)
ended = []


def is_command(params):
    return params["item"]["type"] == "commandExecution"


def places(folder):
    return [f"{folder}/{name}" for name in ours["PLACEHOLDERS"]]


def empty(folder):
    return [name for name in placeholders(folder) if not os.listdir(f"{folder}/{name}")]


def stop(th, turn, since, is_over):
    """Stops the turn, or finds it over already."""
    if is_over:
        a.until("turn/completed", since)
    refusal = (a.ask("turn/interrupt", {"threadId": th, "turnId": turn}).get("error") or {}).get("message", "")
    status = a.until("turn/completed", since)["params"]["turn"]["status"]
    if is_over:
        s.same("the turn does not wait for a command in the background", status, "completed")
        s.check("a stop once the turn is over is refused in the words the app knows", "no active turn" in refusal)
    else:
        s.same("a stop interrupts the turn", [status, refusal], ["interrupted", ""])


def attempt(number, sandbox, wait, yielded, is_to_end=True, by_program=False, is_over=False):
    """One command, whose turn is stopped `wait` seconds after it began; then it is ended too, or left alone.
    `by_program`: the way the 6.x models do it, in a small program that would run one more command after it.
    `is_over`: the turn is over by itself by then, and the folder is no git repository."""
    folder = project(f"s{number}", is_repository=not is_over)
    nap = f"sleep {3 + number / 100}"
    more = {"model": "gpt-6.2-sol"} if by_program else {}
    th = s.thread(a, cwd=folder, approvalPolicy="on-request", sandbox=sandbox, **more)
    if by_program:
        s.model.reply(custom("x1", "exec", (
            f'const r = await tools.exec_command({{cmd: "echo x > begun.txt; {nap}", yield_time_ms: {yielded}}});\n'
            'await tools.exec_command({cmd: "echo x > second.txt"}); text("done");')))
    else:
        s.model.reply(call("c1", "exec_command", {"cmd": f"echo x > begun.txt; {nap}", "yield_time_ms": yielded}))
    since, turn = s.say(a, th, "go", wait=False)
    until(lambda: os.path.exists(f"{folder}/begun.txt"))
    if wait:
        a.until("item/started", since, where=is_command)
        time.sleep(wait)
    stop(th, turn, since, is_over)
    time.sleep(0.4)
    listed = a.result("thread/backgroundTerminals/list", {"threadId": th})["data"]
    told = [item["id"] for item in s.items(a, since, "commandExecution", "item/started")]
    if running(nap):
        s.check("a command that runs on after its turn is listed, by its item",
                told and told == [each["itemId"] for each in listed])
        for each in listed if is_to_end else ():
            asked = {"threadId": th, "processId": each["processId"]}
            if a.result("thread/backgroundTerminals/terminate", asked) == {"terminated": True}:
                ended.append(number)
    over = told and a.until("item/completed", since, where=is_command)
    item = over["params"]["item"] if over else {}
    end = [item.get("status"), item.get("exitCode")]
    was_killed = end != ["completed", 0]
    if number in ended:
        s.check("a command ended as a background terminal has failed, by a code that tells why",
                end[0] == "failed" and end[1] in STOPPED)
    elif wait or is_over:
        s.same("a command that nobody ends runs on to its own end", end, ["completed", 0])
    else:
        s.check("a command that only just began runs on too, or is killed at once, sometimes before it is told of",
                not was_killed or end[1] in STOPPED or not told and not running(nap))
    time.sleep(0.4)
    s.model.clear()
    if by_program:
        s.check("after a stop the program does not go on to its next command",
                not os.path.exists(f"{folder}/second.txt"))
    left = empty(folder)
    if was_killed and sandbox != "danger-full-access":
        theirs = [name for name in ours["PLACEHOLDERS"] if is_over or name != ".git"]
        s.same("a sandbox whose command was killed leaves empty folders", left, theirs)
        s.check("the official record names the empty folders that are left",
                all(ours["is_sandboxes"](f"{folder}/{name}", ours["RECORD"]) for name in left))
    else:
        s.same("a sandbox whose command came to its own end leaves no empty folders", left, [])


s.step("stopped at different moments")
attempt(1, "workspace-write", 0, 20000, is_to_end=False)
attempt(2, "workspace-write", 0.4, 20000, is_to_end=False)
attempt(3, "workspace-write", 1.5, 20000, is_to_end=False)

s.step("ended as a background terminal after the stop")
attempt(4, "workspace-write", 1.5, 20000)
attempt(5, "danger-full-access", 1.5, 20000)

s.step("already in the background when the turn is over, and in a folder that is no git repository")
attempt(6, "workspace-write", 0, 300, is_over=True)

s.step("the same by a program, as the 6.x models work")
attempt(7, "workspace-write", 1, 20000, is_to_end=False, by_program=True)
attempt(8, "workspace-write", 1, 20000, by_program=True)
s.check("some commands were still there to be ended", ended)

s.step("whether a sandbox still uses the folders")
folder = project("busy")
th = s.thread(a, cwd=folder, approvalPolicy="on-request", sandbox="workspace-write")
s.model.reply(call("c1", "exec_command", {"cmd": "echo x > begun.txt; sleep 2", "yield_time_ms": 20000}))
s.model.reply(message("went on", "m"))
since, turn = s.say(a, th, "go", wait=False)
until(lambda: os.path.exists(f"{folder}/begun.txt"))
s.same("while its command runs, some program of the same user sees a mount on each",
       sorted(ours["mounted"](places(folder))), sorted(places(folder)))
a.until("turn/completed", since)
s.check("once the command is over no program sees those mounts, and the folders are gone",
        until(lambda: not ours["mounted"](places(folder)) and not empty(folder)))
s.end()
