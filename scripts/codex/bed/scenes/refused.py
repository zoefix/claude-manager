"""Steps that nobody let it take: declined by the person, stopped by Codex's own limits and then not let out, and
forbidden by a rule.

Relied on by crates/cm-chat/src/codex/rows/command.rs, crates/cm-chat/src/codex/rows/call.rs,
crates/cm-chat/src/codex/approval/command.rs
"""
import os

from bed.events import call, message, patch
from bed.scene import CODEX_HOME, Scene

YES, NO = {"decision": "accept"}, {"decision": "decline"}

s = Scene("refused", model="gpt-5.5")
os.makedirs(f"{CODEX_HOME}/rules", exist_ok=True)
with open(f"{CODEX_HOME}/rules/default.rules", "w", encoding="utf-8") as file:
    file.write('prefix_rule(pattern=["git", "push"], decision="forbidden", justification="nobody pushes from here")\n')
a = s.app()


def turn(words, thread, parts, *answers):
    """What it asked, how the steps it wanted to take stand, and how the turn ended."""
    s.step(words)
    s.model.reply(parts)
    s.model.reply(message("Then not.", "m-" + words.split()[0]))
    since, asked, ended = s.drive(a, thread, words, answers)
    s.model.clear()
    steps = [i["status"] for i in s.items(a, since) if i["type"] in ("commandExecution", "fileChange")]
    return [question["params"] for question in asked], steps, ended and ended["status"]


asks_first = s.thread(a, approvalPolicy="untrusted", sandbox="danger-full-access")
_, steps, ended = turn("first asked about", asks_first, call("c1", "exec_command", {"cmd": "touch first.txt"}), NO)
s.same("a command that is turned down reads declined, and the turn goes on", (steps, ended),
       (["declined"], "completed"))
s.check("it never ran", not os.path.exists("first.txt"))

within = s.thread(a, approvalPolicy="untrusted", sandbox="read-only")
asked, steps, _ = turn("let run, stopped by its limits, then not let out", within,
                       call("c2", "exec_command", {"cmd": "touch second.txt"}), YES, NO)
s.same("one that its limits stopped is asked about again, by an id that says so",
       [(question.get("approvalId") or "").startswith("sandbox-retry:") for question in asked], [False, True])
s.same("not let out then, it reads failed: it did run", steps, ["failed"])
s.check("and wrote nothing", not os.path.exists("second.txt"))

_, steps, _ = turn("change refused", s.thread(a, approvalPolicy="untrusted", sandbox="read-only"),
                   patch("f1", "*** Begin Patch\n*** Add File: third.txt\n+x\n*** End Patch\n"), NO)
s.same("a change that is turned down reads declined", steps, ["declined"])
s.check("and is not made", not os.path.exists("third.txt"))

asked, _, ended = turn("rule forbids it", asks_first, call("c3", "exec_command", {"cmd": "git push origin main"}), NO)
s.same("nobody is asked about what a rule forbids, and the turn goes on", (asked, ended), ([], "completed"))

s.step("read back")
kept = []
for thread in (asks_first, within):
    turns = a.result("thread/turns/list", {"threadId": thread, "limit": 20, "itemsView": "full"})["data"]
    kept.append([i["status"] for t in turns for i in t["items"] if i["type"] == "commandExecution"])
s.same("the history says the same of each", kept, [["declined"], ["failed"]])
s.end()
