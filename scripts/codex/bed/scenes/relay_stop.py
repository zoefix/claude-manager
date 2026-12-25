"""Through our relay: stopping a command. It is gone, the next one never runs, the project has nothing new in it.

Relied on by apps/desktop/guest/codex/leftovers.py, crates/cm-chat/src/codex/conversation/stop.rs
"""
import os
import time

from bed.client import until
from bed.events import call, message
from bed.scene import Scene
from bed.relay import PLACEHOLDERS, placeholders, project, relay, running, stop

s = Scene("relay_stop", model="gpt-5.5")
s.server()


def begun(name, nap, is_repository=False, before=(), sandbox="workspace-write"):
    """A conversation whose first command naps; the model would run a second one after it."""
    folder = project(name, is_repository)
    for each in before:
        os.mkdir(f"{folder}/{each}")
    a = relay(s, name, folder)
    th = s.thread(a, cwd=folder, approvalPolicy="on-request", sandbox=sandbox)
    s.model.reply(call("c1", "exec_command", {"cmd": f"echo x > begun.txt; {nap}", "yield_time_ms": 20000}))
    s.model.reply(call("c2", "exec_command", {"cmd": "echo x > second.txt"}))
    s.model.reply(message("all done", "m"))
    since, turn = s.say(a, th, "go", wait=False)
    until(lambda: os.path.exists(f"{folder}/begun.txt"))
    return a, folder, th, since, turn


def inside(folder):
    return sorted(name for name in os.listdir(folder) if name != "begun.txt")


def stopped(a, folder, th, since, turn, nap, left):
    """Stops the turn as the app does; `left` is what the project then has in it."""
    s.same("a stop interrupts the turn", stop(a, th, turn, since), "interrupted")
    time.sleep(1.2)
    s.model.clear()
    until(lambda: inside(folder) == left)
    s.same("the project has nothing in it but what was there", inside(folder), left)
    s.check("the stopped command is gone", running(nap) == 0)
    s.check("the relay goes on after a stop", not a.gone)


s.step("in a folder that is no git repository")
a, folder, th, since, turn = begun("plain", "sleep 31.1")
s.check("while it runs the sandbox's empty folders are there",
        until(lambda: placeholders(folder) == list(PLACEHOLDERS)))
a.until("item/started", since, where=lambda params: params["item"]["type"] == "commandExecution")
stopped(a, folder, th, since, turn, "sleep 31.1", left=[])
s.same("a command that was told of before the stop has failed",
       [item["status"] for item in s.items(a, since, "commandExecution")], ["failed"])

s.step("stopped as soon as it runs, in a git repository that has an empty folder of its own")
a, folder, th, since, turn = begun("own", "sleep 31.2", is_repository=True, before=[".codex"])
stopped(a, folder, th, since, turn, "sleep 31.2", left=[".codex", ".git"])

s.step("and the conversation goes on: another command there, stopped again")
s.model.reply(call("c3", "exec_command", {"cmd": "echo x > third.txt; sleep 31.3", "yield_time_ms": 20000}))
s.model.reply(message("all done", "m"))
since, turn = s.say(a, th, "again", wait=False)
until(lambda: os.path.exists(f"{folder}/third.txt"))
stopped(a, folder, th, since, turn, "sleep 31.3", left=[".codex", ".git", "third.txt"])

s.step("while another conversation's command runs in the same folder")
a, folder, th, since, turn = begun("shared", "sleep 31.4")
b = relay(s, "other", folder)
other = s.thread(b, cwd=folder, approvalPolicy="on-request", sandbox="workspace-write")
s.model.clear()
s.model.reply(call("c4", "exec_command", {"cmd": "echo x > other.txt; sleep 7.4", "yield_time_ms": 20000}))
s.model.reply(message("all done", "m"))
b_since, _ = s.say(b, other, "go", wait=False)
until(lambda: os.path.exists(f"{folder}/other.txt"))
s.same("a stop interrupts the turn", stop(a, th, turn, since), "interrupted")
time.sleep(1)
s.same("the other's command runs on, and the folders stay as long as it needs them",
       [running("sleep 7.4"), placeholders(folder)], [1, list(PLACEHOLDERS)])
b.until("turn/completed", b_since)
until(lambda: not running("sleep 7.4"))
a.send({"type": "tidy"})
s.check("the folders go once nobody needs them", until(lambda: not placeholders(folder)))

s.step("nothing it does not know is touched")
folder = project("full")
for name in PLACEHOLDERS:
    os.mkdir(f"{folder}/{name}")
a = relay(s, "full", folder)
a.told("ready")
a.send({"type": "tidy"})
time.sleep(1)
s.same("four empty folders of the person's own stay", placeholders(folder), list(PLACEHOLDERS))
a.end()
s.same("the person's own folders stay as the relay ends, too", placeholders(folder), list(PLACEHOLDERS))
s.end()
