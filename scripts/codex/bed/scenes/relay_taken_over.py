"""Through our relay: another relay takes over in the middle of a sandboxed command, as when the app's own service
starts again, and then the command is stopped. The project has nothing new in it either.

Relied on by apps/desktop/guest/codex/leftovers.py, crates/cm-daemon/src/chat/codex/lifecycle.rs
"""
import os
import signal

from bed.client import until
from bed.events import call, message
from bed.scene import Scene
from bed.relay import PLACEHOLDERS, placeholders, project, relay, running, stop

s = Scene("relay_taken_over", model="gpt-5.5")
s.server()


def begun(name, folder, nap):
    a = relay(s, name, folder)
    th = s.thread(a, cwd=folder, approvalPolicy="on-request", sandbox="workspace-write")
    s.model.reply(call("c1", "exec_command", {"cmd": f"echo x > {name}.txt; {nap}", "yield_time_ms": 20000}))
    s.model.reply(message("all done", "m"))
    since, turn = s.say(a, th, "go", wait=False)
    until(lambda: os.path.exists(f"{folder}/{name}.txt"))
    until(lambda: placeholders(folder) == list(PLACEHOLDERS))
    s.model.clear()
    return a, th, since, turn


s.step("the relay is killed while a command runs; the next one stops it")
folder = project("killed")
a, th, _, turn = begun("a", folder, "sleep 51.1")
a.program.send_signal(signal.SIGKILL)
a.program.wait()
b = relay(s, "b", folder)
b.told("ready")
since = b.mark()
b.result("thread/resume", {"threadId": th, "cwd": folder})
s.same("the turn is stopped", stop(b, th, turn, since), "interrupted")
s.check("the command is gone", until(lambda: not running("sleep 51.1")))
s.check("the project has nothing new in it", until(lambda: sorted(os.listdir(folder)) == ["a.txt"]))

s.step("two conversations' commands at once, in a repository with an empty folder of the person's")
folder = project("shared", is_repository=True)
os.mkdir(f"{folder}/.codex")
a, th, since, turn = begun("one", folder, "sleep 51.2")
c, other, c_since, c_turn = begun("two", folder, "sleep 51.3")
s.same("the first is stopped", stop(a, th, turn, since), "interrupted")
a.end()
s.check("the second's are still there", placeholders(folder) == list(PLACEHOLDERS) and running("sleep 51.3") == 1)
s.same("so is the second", stop(c, other, c_turn, c_since), "interrupted")
s.check("then only the person's stays", until(lambda: placeholders(folder) == [".codex", ".git"]))
s.end()
