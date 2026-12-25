"""What asks first in each of the app's modes, what each answer brings about, and how long it holds.

Relied on by crates/cm-chat/src/codex/controls/modes.rs, crates/cm-chat/src/codex/approval/mod.rs,
crates/cm-chat/src/codex/approval/command.rs, crates/cm-chat/src/codex/approval/file_change.rs
"""
from bed.events import call, message, patch
from bed.scene import CODEX_HOME, WORK, Scene

SANDBOXES = {"read-only": {"type": "readOnly"}, "workspace-write": {"type": "workspaceWrite"},
             "danger-full-access": {"type": "dangerFullAccess"}}
WENT = {"completed": "run", "failed": "stopped", "declined": "declined", None: "refused"}
TRIED = ("a read", "a write inside", "a write outside", "a command the model asks for", "a file change")
# How each goes in the app's modes. The other pairs are for the sample.
IN_MODE = {
    ("on-request", "read-only"): [
        "run unasked", "stopped unasked", "stopped unasked", "asked about and run", "asked about and run"],
    ("on-request", "workspace-write"): [
        "run unasked", "run unasked", "stopped unasked", "asked about and run", "run unasked"],
    ("never", "danger-full-access"): [
        "run unasked", "run unasked", "run unasked", "refused unasked", "run unasked"],
}


def command(call_id, words, **more):
    return call(call_id, "exec_command", {"cmd": words, **more})


def drive(thread, parts, answer="accept", words="go", **params):
    """A turn in which the model calls a tool: the question, the item when it began and ended, the turn's end."""
    s.model.reply(parts)
    s.model.reply(message("went on", "m"))
    since, asked, turn = s.drive(a, thread, words, [{"decision": answer}], **params)
    s.model.clear()
    begun, ended = ([i for i in s.items(a, since, method=method) if i["type"] in ("commandExecution", "fileChange")]
                    for method in ("item/started", "item/completed"))
    return *(found[0] if found else None for found in (asked, begun, ended)), turn and turn["status"]


def run(*given, **params):
    """The same in a few words."""
    asked, _, ended, _ = drive(*given, **params)
    went = WENT[ended and ended["status"]]
    return f"asked about and {went}" if asked else f"{went} unasked"


def opened(**params):
    r = a.result("thread/start", {"cwd": WORK, **params})
    return r["approvalPolicy"], r["sandbox"]["type"], r["sandbox"].get("networkAccess", False)


s = Scene("permissions", model="gpt-5.5")
a = s.app()

s.step("which values each field takes")
policies = ("untrusted", "on-request", "never")
s.same("the answer says when it asks", tuple(opened(approvalPolicy=policy)[0] for policy in policies), policies)
# For the sample: values that it does not take, and one that the app never gives.
for policy in ("on-failure", "unless-trusted",
               {"granular": {"sandbox_approval": True, "rules": True, "mcp_elicitations": True}}):
    a.ask("thread/start", {"cwd": WORK, "approvalPolicy": policy})
for sandbox, policy in SANDBOXES.items():
    s.same(f"the answer names {sandbox}, without the network", opened(sandbox=sandbox)[1:], (policy["type"], False))
a.ask("thread/start", {"cwd": WORK, "sandbox": "readOnly"})
s.same("whoever gives nothing gets the strictest mode", opened(), ("on-request", "readOnly", False))

for policy in policies:
    for sandbox in SANDBOXES:
        s.step(f"{policy}, {sandbox}")
        th = s.thread(a, approvalPolicy=policy, sandbox=sandbox)
        came = [run(th, command("k1", "ls")), run(th, command("k2", "touch in.txt")),
                run(th, command("k3", "touch /home/lab/out.txt")),
                run(th, command("k4", "touch /home/lab/up.txt", sandbox_permissions="require_escalated",
                                justification="May I write there?")),
                run(th, patch("k5", f"*** Begin Patch\n*** Add File: p-{policy}-{sandbox}.txt\n+x\n*** End Patch\n"))]
        for what, now, wanted in zip(TRIED, came, IN_MODE.get((policy, sandbox), came)):
            if (policy, sandbox) in IN_MODE:
                s.same(f"{what} is {wanted}", now, wanted)

s.step("each answer to a command")
th = s.thread(a, approvalPolicy="untrusted", sandbox="danger-full-access")
asked, begun, _, _ = drive(th, command("a1", "touch one.txt"))
question = asked["params"]
s.same("the question is about an item that began before it",
       (asked["method"], question["threadId"], question["itemId"]),
       ("item/commandExecution/requestApproval", th, begun["id"]))
s.same("it has the command as the shell gets it, and where", (question["command"], question["cwd"]),
       ("/bin/bash -lc 'touch one.txt'", WORK))
s.same("and the rule that a yes for ever would write",
       [d["acceptWithExecpolicyAmendment"] for d in question["availableDecisions"] if isinstance(d, dict)],
       [{"execpolicy_amendment": ["touch", "one.txt"]}])
s.same("after a yes the same is asked about again", run(th, command("a2", "touch one.txt")), "asked about and run")
s.same("after a yes for this conversation another one is, the same is not",
       [run(th, command("a3", "touch two.txt"), "acceptForSession"), run(th, command("a4", "touch two.txt")),
        run(th, command("a5", "touch three.txt"))], ["asked about and run", "run unasked", "asked about and run"])
_, _, ended, turn = drive(th, command("a6", "touch four.txt"), "decline")
s.same("after a no it is declined, and the turn goes on", (ended["status"], turn), ("declined", "completed"))
# For the sample: the app never answers so.
drive(th, command("a7", "touch five.txt"), "cancel")
for_ever = {"acceptWithExecpolicyAmendment": {"execpolicy_amendment": ["touch"]}}
s.same("after a yes for ever whatever begins so is not asked about",
       [run(th, command("a8", "touch six.txt"), for_ever), run(th, command("a9", "touch seven.txt"))],
       ["asked about and run", "run unasked"])
with open(f"{CODEX_HOME}/rules/default.rules", encoding="utf-8") as file:
    s.same("it is a rule in the account's own file", file.read(), 'prefix_rule(pattern=["touch"], decision="allow")\n')
other = s.thread(a, approvalPolicy="untrusted", sandbox="danger-full-access")
strict = s.thread(a, approvalPolicy="on-request", sandbox="read-only")
s.same("which frees it from the sandbox too", run(strict, command("a11", "touch /home/lab/nine.txt")), "run unasked")
s.same("in every conversation", run(other, command("a10", "touch eight.txt")), "run unasked")

s.step("a file change: yes for this conversation, and no")
th = s.thread(a, approvalPolicy="untrusted", sandbox="workspace-write")
add = "*** Begin Patch\n*** Add File: {0}\n+one\n*** End Patch\n"
edit = "*** Begin Patch\n*** Update File: {0}\n@@\n-{1}\n+{2}\n*** End Patch\n"
asked, begun, _, _ = drive(th, patch("f1", add.format("f.txt")), "acceptForSession")
s.same("the question only names an item, which began before it and has the change",
       (asked["method"], asked["params"]["itemId"],
        [(change["path"], change["kind"], change["diff"]) for change in begun["changes"]]),
       ("item/fileChange/requestApproval", begun["id"], [(f"{WORK}/f.txt", {"type": "add"}, "one\n")]))
s.same("the same file is not asked about again, others are",
       [run(th, patch("f2", edit.format("f.txt", "one", "two"))), run(th, patch("f3", add.format("g.txt")), "decline"),
        run(th, patch("f4", add.format("/home/lab/h.txt")))],
       ["run unasked", "asked about and declined", "asked about and run"])
# For the sample.
drive(s.thread(a, approvalPolicy="never", sandbox="read-only"),
      command("n1", "mkdir /home/lab/n1", sandbox_permissions="require_escalated", justification="May I?"))

s.step("another mode comes with a message")
FULL, WRITE, READ = SANDBOXES["danger-full-access"], SANDBOXES["workspace-write"], SANDBOXES["read-only"]
th = s.thread(a, approvalPolicy="on-request", sandbox="read-only")
s.same("it holds for that turn, and for the next one that says nothing of it",
       [run(th, command("t1", "mkdir /home/lab/t1"), approvalPolicy="never", sandboxPolicy=FULL),
        run(th, command("t2", "mkdir /home/lab/t2"))], ["run unasked", "run unasked"])
# For the sample: changed without a message, also while a turn runs and while a question is open.
a.ask("thread/settings/update", {"threadId": th, "approvalPolicy": "untrusted", "sandboxPolicy": WRITE})
drive(th, command("t3", "mkdir t3"))
for words, first, then in (("wider", READ, FULL), ("narrower", FULL, READ)):
    a.ask("thread/settings/update", {"threadId": th, "approvalPolicy": "never", "sandboxPolicy": first})
    s.model.reply(command("t4", "sleep 1.2; echo slept"))
    s.model.reply(command("t5", f"mkdir /home/lab/t5-{words}"))
    s.model.reply(message("went on", "m"))
    since, turn = s.say(a, th, "go", wait=False)
    a.until("item/started", since, where=lambda p: p["item"]["type"] == "commandExecution")
    a.ask("thread/settings/update", {"threadId": th, "sandboxPolicy": then})
    a.until("turn/completed", since)
    drive(th, command("t6", f"mkdir /home/lab/t6-{words}"))
a.ask("thread/settings/update", {"threadId": th, "approvalPolicy": "untrusted", "sandboxPolicy": FULL})
s.model.reply(command("t7", "mkdir t7"))
s.model.reply(message("went on", "m"))
since, _ = s.say(a, th, "go", wait=False)
question = a.question()
a.ask("thread/settings/update", {"threadId": th, "approvalPolicy": "never"})
a.answer(question, {"decision": "accept"})
a.until("turn/completed", since)

s.step("read again later")
th = s.thread(a, approvalPolicy="untrusted", sandbox="read-only")
for words, decision in (("said yes", "accept"), ("said no", "decline")):
    drive(th, command("h-" + decision, f"mkdir /home/lab/h-{decision}"), decision, words)
turns = a.result("thread/turns/list", {"threadId": th, "limit": 9, "itemsView": "full"})["data"]
s.same("the history keeps which one was declined",
       [i["status"] == "declined" for t in reversed(turns) for i in t["items"] if i["type"] == "commandExecution"],
       [False, True])
# For the sample: the sandbox by the name that only the opening knows.
since = a.mark()
a.ask("turn/start", {"threadId": th, "input": [{"type": "text", "text": "x"}], "sandbox": "read-only"})
a.until("turn/completed", since)
s.end()
