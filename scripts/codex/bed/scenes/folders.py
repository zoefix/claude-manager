"""Where a conversation works: opened with a folder or without one, while somebody has it open and afterwards, as a
fork, and once its folder is gone. And what is said to somebody who comes as it is being let go of.

Relied on by crates/cm-chat/src/codex/conversation/link.rs, crates/cm-chat/src/codex/conversation/folder.rs,
crates/cm-chat/src/codex/ending.rs, crates/cm-daemon/src/codex/threads.rs,
crates/cm-daemon/src/chat/codex/in_worktrees.rs, crates/cm-daemon/src/chat/codex/recent.rs
"""
import json
import os
import shutil
import time

from bed.client import PATIENCE
from bed.events import call, message
from bed.scene import WORK, Scene

ASKED = {"limit": 100, "sortKey": "created_at", "modelProviders": [], "useStateDbOnly": True,
         "sourceKinds": ["cli", "vscode", "exec", "appServer", "unknown"]}
CLOSING = " is closing; retry "
TREE, OTHER = f"{WORK}/app/tree", f"{WORK}/other"
for folder in (TREE, OTHER):
    os.makedirs(folder)

s = Scene("folders", model="gpt-5.5", top="thread_unload_delay_secs = 0")
_, path = s.server()
a, b = s.join("a", path), s.join("b", path)


def leave(thread):
    for client in (a, b):
        client.ask("thread/unsubscribe", {"threadId": thread})


def let_go(thread):
    """Everybody leaves the conversation, and the service lets go of it."""
    since = a.mark()
    leave(thread)
    a.until("thread/status/changed", since,
            where=lambda p: (p["threadId"], p["status"]["type"]) == (thread, "notLoaded"))


def opened(client, thread, method="thread/resume", **params):
    """The folder it is in, as the answer says. One that was let go of is closing for a moment yet."""
    end = time.monotonic() + PATIENCE
    while True:
        try:
            return client.result(method, {"threadId": thread, "excludeTurns": True, **params})["cwd"]
        except RuntimeError as refusal:
            if CLOSING not in str(refusal) or time.monotonic() > end:
                raise
        time.sleep(0.05)


def refused(thread):
    """What somebody is told who comes back in the very moment that everybody left."""
    for _ in range(40):
        leave(thread)
        answer = a.ask("thread/resume", {"threadId": thread, "excludeTurns": True})
        if "error" in answer:
            return answer["error"]["message"]
    return "it opened every time"


def works_in(client, thread, **params):
    """Where a command runs in its next turn."""
    s.model.reply(call("c1", "exec_command", {"cmd": "pwd"}))
    s.model.reply(message("went on", "m1"))
    since, _ = s.say(client, thread, "where", **params)
    ran = s.items(client, since, "commandExecution")
    return ran and (ran[0]["aggregatedOutput"] or "").strip()


def reviewed_in(client, thread):
    """Where a command of a reviewer runs, who is given no folder."""
    s.model.reply(call("c1", "exec_command", {"cmd": "pwd"}))
    s.model.reply(message(json.dumps({
        "findings": [], "overall_correctness": "patch is correct", "overall_explanation": "Nothing to say.",
        "overall_confidence_score": 0.9}), "r1"))
    since = client.mark()
    client.result("review/start", {"threadId": thread, "target": {"type": "uncommittedChanges"}})
    client.until("turn/completed", since)
    s.model.clear()
    ran = s.items(client, since, "commandExecution")
    return ran and (ran[0]["aggregatedOutput"] or "").strip()


def listed(thread):
    return next(row["cwd"] for row in a.result("thread/list", ASKED)["data"] if row["id"] == thread)


s.step("opened again")
th = s.thread(a, cwd=TREE)
s.same("it works in the folder it began in, and the list says so", [works_in(a, th), listed(th)], [TREE, TREE])
s.same("while somebody has it open it stays there, whichever folder is named", opened(b, th, cwd=OTHER), TREE)
let_go(th)
s.same("without a folder it goes on in its own", [opened(a, th), works_in(a, th)], [TREE, TREE])
let_go(th)
s.same("with another one it moves there", [opened(a, th, cwd=OTHER), works_in(a, th), listed(th)], [OTHER] * 3)
let_go(th)
s.same("and there it stays", opened(a, th), OTHER)
s.same("as it is being let go of it does not open", refused(th),
       f"thread {th}{CLOSING}thread/resume after the thread is closed")
s.same("and does a moment later", opened(a, th), OTHER)

s.step("a fork")
s.same("without a folder it is where the first one is", opened(a, th, "thread/fork"), OTHER)
s.same("else in the one that is named", opened(a, th, "thread/fork", cwd=TREE), TREE)

s.step("its folder is gone")
let_go(th)
shutil.rmtree(OTHER)
s.same("it opens all the same, and says where it was", opened(a, th), OTHER)
s.same("a turn that names another folder moves it there, and there it stays",
       [works_in(a, th, cwd=TREE), works_in(a, th), listed(th)], [TREE] * 3)
let_go(th)
s.same("also when it is opened again", opened(a, th), TREE)
let_go(th)
shutil.rmtree(TREE)
opened(a, th)
a.result("thread/settings/update", {"threadId": th, "cwd": WORK})
s.same("a review, which names none, goes by the settings told before it; so does the next turn",
       [reviewed_in(a, th), works_in(a, th)], [WORK, WORK])
s.end()
