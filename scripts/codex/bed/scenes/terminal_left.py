"""The terminal's window is closed, or its program killed, in the middle of a turn begun in it: the turn goes on, what
it asks stays open in the app's chat, and the chat has its end. So the app closes a terminal without asking first.

Relied on by apps/desktop/src/features/sidebar/projectBulk/unfinished.ts,
apps/desktop/src/features/terminal/besideChat.ts
"""
import os
import signal

from bed.client import until
from bed.events import call, message
from bed.relay import project
from bed.scene import Scene
from bed.terminal import Terminal

WAITS = "touch {0}.begun; until [ -e {0}.go ]; do sleep 0.1; done; touch {0}.done"
WAYS = (("closed", signal.SIGHUP, "APPLE", "PEAR"), ("killed", signal.SIGKILL, "PEAR", "GRAPE"))

s = Scene("terminal_left", model="gpt-5.5")
_, path = s.server()
a = s.join("a", path)
folder = project("app", is_repository=True)


def answer(*parts):
    """Not to the terminal program, which has the model make up a title as well."""
    s.model.reply(*parts, when=lambda body: "single-line task title" not in str(body["input"][-1:]))


def there(name):
    return os.path.exists(f"{folder}/{name}")


def taken_up(thread, last):
    screen = Terminal("resume", thread, folder=folder)
    s.check("the terminal takes it up", screen.settle(last))
    return screen


def ending(since):
    """How the turn ends in the chat, and with which words."""
    ended = a.until("turn/completed", since)
    return ended and ended["params"]["turn"]["status"], [i["text"] for i in s.items(a, since, "agentMessage")]


th = s.thread(a, cwd=folder)
answer(message("APPLE", "m0"))
s.say(a, th, "first from the chat")
for title, how, last, words in WAYS:
    s.step(f"{title} while a command runs")
    screen = taken_up(th, last)
    answer(call(f"c-{title}", "exec_command", {"cmd": WAITS.format(title), "yield_time_ms": 25000}))
    answer(message(words, f"m-{title}"))
    since = a.mark()
    screen.type("from the terminal")
    s.check("the command runs", until(lambda: there(f"{title}.begun")))
    s.check("the program is gone", screen.close(how))
    with open(f"{folder}/{title}.go", "w", encoding="utf-8"):
        pass
    s.same("the turn ends as it would have", ending(since), ("completed", [words]))
    s.check("the command was not cut off", there(f"{title}.done"))

s.step("closed while it asks")
th = s.thread(a, cwd=folder, approvalPolicy="untrusted", sandbox="workspace-write")
answer(message("LEMON", "m1"))
s.say(a, th, "second from the chat")
screen = taken_up(th, "LEMON")
answer(call("c1", "exec_command", {"cmd": "touch one.txt"}))
answer(message("MELON", "m2"))
since = a.mark()
screen.type("from the terminal")
asked = a.question()
s.check("both ask", asked and screen.wait("Would you like to run"))
s.check("the program is gone", screen.close())
s.check("the chat asks still", a.until("serverRequest/resolved", since, 1.5) is None and not there("one.txt"))
a.answer(asked, {"decision": "accept"})
s.same("answered there, the turn goes on", ending(since), ("completed", ["MELON"]))
s.check("the command ran", there("one.txt"))
s.end()
