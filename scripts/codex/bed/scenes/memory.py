"""How much memory the server takes with a few conversations open: not so much that an account's Linux has no room for
it, or that the app could not leave it running while somebody talks.

Relied on by crates/cm-daemon/src/codex/keeper.rs
"""
import time

from bed.events import custom, message
from bed.processes import own_memory
from bed.scene import Scene
from bed.terminal import Terminal

s = Scene("memory", model="gpt-6.2-sol")
server, path = s.server()
a = s.join("a", path)


def takes(words, most, program=server):
    """Checked against some three times of what it took when the app was made."""
    now = own_memory(program.pid)
    s.check(f"{words}: {now} MB, and no more than {most}", now <= most)


s.step("conversations that rest")
takes("none is open", 60)
threads = [s.thread(a) for _ in range(3)]
takes("three are open", 100)
for th in threads:
    s.model.reply(message("hello", "m1"))
    s.say(a, th, "hi")
takes("a turn was in each", 170)

s.step("one that works")
s.model.reply(custom("x1", "exec", 'text(await tools.exec_command({cmd: "echo hi; sleep 1"}));'))
s.model.reply(message(" ".join(["word"] * 150), "m2", pause=0.01))
since, _ = s.say(a, threads[0], "work", wait=False)
most = 0
while not s.named(a, since, "turn/completed") and not a.gone:
    most = max(most, own_memory(server.pid))
    time.sleep(0.05)
s.check(f"at the most while a command runs: {most} MB, and no more than 200", 0 < most <= 200)
screen = Terminal()
screen.settle()
takes("a terminal beside it, which has the same server", 110, screen)
screen.leave()
s.end()
