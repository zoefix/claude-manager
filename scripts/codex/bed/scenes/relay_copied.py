"""Through our relay: a copy taken up right after it was made has the settings it is taken up with.

Relied on by crates/cm-daemon/src/chat/codex/ask.rs, crates/cm-daemon/src/chat/codex/settings.rs,
crates/cm-chat/src/codex/conversation/link.rs
"""
from bed.events import call, message
from bed.relay import project, relay
from bed.scene import Scene

SETTINGS = {"config": {"shell_environment_policy.set": {"CM_TOOLS": "on"}}}
FREE = {"approvalPolicy": "never", "approvalsReviewer": "user", "sandbox": "danger-full-access"}

s = Scene("relay_copied", model="gpt-5.5")
s.server()
folder = project("copied")
a = relay(s, "a", folder)
th = a.result("thread/start", {"cwd": folder, **FREE, **SETTINGS})["thread"]["id"]
s.model.reply(message("one", "m1"))
s.say(a, th, "first", clientUserMessageId="k1")

s.step("a copy, left at once and taken up by another")
copy = a.result("thread/fork", {"threadId": th, "excludeTurns": True, "approvalsReviewer": "user"})["thread"]["id"]
a.result("thread/unsubscribe", {"threadId": copy})
b = relay(s, "b", folder)
opened = b.result("thread/resume", {"threadId": copy, "cwd": folder, "excludeTurns": True, **FREE, **SETTINGS})
s.same("the answer to thread/resume tells the modes that the copy is taken up with",
       [opened["approvalPolicy"], opened["sandbox"]["type"]],
       ["never", "dangerFullAccess"])
s.model.reply(call("c1", "exec_command", {"cmd": "echo [$CM_TOOLS] > env.txt"}))
s.model.reply(message("two", "m2"))
s.say(b, copy, "go on", clientUserMessageId="k1", approvalPolicy="never", sandboxPolicy={"type": "dangerFullAccess"})
s.same("the commands of a copy have the variables it is taken up with", open(f"{folder}/env.txt").read(), "[on]\n")
s.end()
