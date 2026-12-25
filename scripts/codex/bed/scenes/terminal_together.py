"""A conversation that is open in the app and in the official terminal program at once: each hears what the other says,
a question answered in one is gone from the other, and the terminal brings no server of its own. And which
conversations the terminal takes up, what it asks before, and that it leaves them their names.

Relied on by crates/cm-daemon/src/streams/attach/opening.rs, crates/cm-chat/src/codex/conversation/cards.rs,
crates/cm-chat/src/codex/conversation/stop.rs, crates/cm-chat/src/codex/conversation/lines.rs,
apps/desktop/src/features/terminal/besideChat.ts
"""
import os

from bed import daemon
from bed.events import call, message
from bed.relay import project
from bed.scene import CODEX_HOME, Scene
from bed.terminal import Terminal

ASKS = {"approvalPolicy": "untrusted", "sandbox": "workspace-write"}
FREE = {"approvalPolicy": "never", "sandboxPolicy": {"type": "dangerFullAccess"}}
CARD, WHICH = "Would you like to run", "Use session directory"
ESC = "\x1b"

s = Scene("terminal_together", model="gpt-5.5")
_, path = s.server()
a = s.join("a", path)
folder, other = project("app", is_repository=True), project("other", is_repository=True)


def is_title(body):
    """The terminal program has the model make up a title as well."""
    return "single-line task title" in str(body["input"][-1:])


def answer(*parts):
    s.model.reply(*parts, when=lambda body: not is_title(body))


def said(since):
    return [part["text"] for item in s.items(a, since, "userMessage") for part in item["content"]]


def heard(since):
    return [item["text"] for item in s.items(a, since, "agentMessage")]


s.step("the terminal takes it up")
fresh = s.thread(a, cwd=folder, **ASKS)
th = s.thread(a, cwd=folder, **ASKS)
answer(message("APPLE", "m1"))
s.say(a, th, "first from the chat")
a.result("thread/name/set", {"threadId": th, "name": "The report"})
screen = Terminal("resume", th, folder=folder)
s.check("it shows what was said before", screen.settle("first from the chat", "APPLE"))
s.check("in its own folder it does not ask where to work", WHICH not in screen.text())

s.step("the terminal says something")
answer(message("PEAR", "m2"))
since = a.mark()
screen.type("second from the terminal")
s.check("the chat hears it to its end", a.until("turn/completed", since))
s.same("what was said", said(since), ["second from the terminal"])
s.same("and the answer", heard(since), ["PEAR"])

s.step("the chat says something")
answer(message("GRAPE", "m3"))
at = len(screen.raw)
s.say(a, th, "third from the chat")
s.check("the terminal shows it, and the answer", screen.wait("third from the chat", at) and screen.wait("GRAPE", at))

s.step("a question answered in the chat")
answer(call("c1", "exec_command", {"cmd": "touch one.txt"}))
answer(message("LEMON", "m4"))
at, since = len(screen.raw), a.mark()
screen.type("fourth from the terminal")
asked = a.question()
s.check("both ask", asked and screen.wait(CARD, at) and screen.wait("touch one.txt", at))
a.answer(asked, {"decision": "accept"})
s.check("the turn goes on", a.until("turn/completed", since) and screen.wait("LEMON", at))
s.check("the command ran", os.path.exists(f"{folder}/one.txt"))

s.step("a question answered in the terminal")
answer(call("c2", "exec_command", {"cmd": "touch two.txt"}))
answer(message("MELON", "m5"))
at, since = len(screen.raw), a.mark()
screen.type("fifth from the terminal")
asked = a.question()
s.same("the terminal's own card of before is gone: it takes words again", said(since), ["fifth from the terminal"])
s.check("both ask", asked and screen.wait(CARD, at) and screen.wait("touch two.txt", at))
screen.press("y")
resolved = a.until("serverRequest/resolved", since)
s.check("the chat hears that this very question is answered",
        resolved and resolved["params"]["requestId"] == asked["id"])
s.check("the turn goes on", a.until("turn/completed", since))
s.check("the command ran", os.path.exists(f"{folder}/two.txt"))

s.step("a turn stopped from the terminal")
answer(call("c3", "exec_command", {"cmd": "sleep 60"}))
at = len(screen.raw)
since, turn = s.say(a, th, "sixth from the chat", wait=False, **FREE)
a.until("item/started", since, where=lambda told: told["item"]["type"] == "commandExecution")
s.check("the terminal shows it at work", screen.wait("esc to interrupt", at))
screen.press(ESC)
ended = a.until("turn/completed", since, where=lambda told: told["turn"]["id"] == turn)
s.same("the chat hears that it was stopped", ended and ended["params"]["turn"]["status"], "interrupted")

s.step("the terminal is closed")
screen.leave()
s.check("it ends", screen.done)
answer(message("CHERRY", "m6"))
since, _ = s.say(a, th, "last from the chat")
s.same("the chat goes on", heard(since), ["CHERRY"])
s.same("the conversation keeps its name", a.result("thread/read", {"threadId": th})["thread"]["name"], "The report")

s.step("from another folder")
screen = Terminal("resume", th, folder=other)
s.check("it asks where to work", screen.settle(WHICH))
screen.leave()

s.step("one that nobody said anything in")
screen = Terminal("resume", fresh, folder=folder)
s.check("it does not open", screen.wait(f"no rollout found for thread id {fresh}"))
screen.leave()

s.step("nothing of its own")
s.same("one server, and no updater", daemon.running(), ["server: codex app-server --listen unix://"])
s.check("no copy of the program", not os.path.exists(f"{CODEX_HOME}/packages"))
s.end()
