"""The official program ends while a command runs, in its sandbox and without one: the command ends with it.

Relied on by crates/cm-daemon/src/crew/engine/program/process.rs, crates/cm-daemon/src/crew/engine/codex/rpc.rs,
crates/cm-daemon/src/team/converse.rs
"""
import signal
import subprocess
import time

from bed.client import until
from bed.events import call
from bed.scene import Scene

s = Scene("ending", model="gpt-5.5")


def running(words):
    every = subprocess.run(["ps", "-eo", "args"], capture_output=True, text=True, check=True).stdout
    return sum(line.strip() == words for line in every.splitlines())


def attempt(number, how, sandbox, interrupt):
    """The program's exit code, and how many of its command are left."""
    nap = f"sleep {40 + number / 10}"
    a = s.app(f"p{number}")
    th = s.thread(a, sandbox=sandbox)
    s.model.reply(call("c1", "exec_command", {"cmd": nap, "yield_time_ms": 20000}))
    since, turn = s.say(a, th, "go", wait=False)
    until(lambda: running(nap))
    time.sleep(0.5)
    began = running(nap)
    if interrupt:
        a.ask("turn/interrupt", {"threadId": th, "turnId": turn})
        a.until("turn/completed", since)
    how(a.program)
    until(lambda: a.program.poll() is not None, 5)  # the app waits no longer before it kills it
    until(lambda: not running(nap))
    s.model.clear()
    return began > 0, a.program.poll(), running(nap)


def input_closed(program):
    program.stdin.close()


def told_to_end(program):
    program.send_signal(signal.SIGTERM)


def killed(program):
    program.send_signal(signal.SIGKILL)


WAYS = {input_closed: ("its input is closed", 0), told_to_end: ("it is told to end", 0), killed: ("it is killed", -9)}

number = 0
for sandbox in ("danger-full-access", "workspace-write"):
    s.step(f"with {sandbox}")
    for how, (words, code) in WAYS.items():
        for interrupt in (False, True):
            number += 1
            when = "after a stop" if interrupt else "in the turn"
            s.same(f"{words} {when}: it ends in time, and its command with it",
                   attempt(number, how, sandbox, interrupt), (True, code, 0))
s.end()
