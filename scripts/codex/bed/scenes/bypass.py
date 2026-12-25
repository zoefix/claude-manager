"""What is still refused or asked when everything is allowed: rm -f and the like, MCP tools, and an own rule.

Relied on by crates/cm-chat/src/codex/controls/modes.rs, crates/cm-chat/src/codex/approval/command.rs,
crates/cm-daemon/src/crew/engine/codex/open.rs, crates/cm-daemon/src/crew/engine/codex/requests.rs
"""
import os

from bed.events import call, message, patch
from bed.scene import CODEX_HOME, Scene

SERVER = """
[mcp_servers.notes]
command = "python3"
args = ["-B", "/bed/bed/mcp_server.py"]
"""
RUN = ("commandExecution", "fileChange", "mcpToolCall")
YES = {"decision": "accept"}
FORCED = ("rm -rf built", "rm -f one", "cd . && rm -rf built", "env A=1 rm -rf built")
REFUSED, ASKED, UNASKED = ([], []), (["commandExecution"], ["completed"]), ([], ["completed"])


def one(client, thread, parts, answer=YES):
    """A turn in which the model calls a tool: what the person was asked, and how the item ended."""
    s.model.reply(parts)
    s.model.reply(message("went on", "m"))
    since, asked, _ = s.drive(client, thread, "go", [answer])
    s.model.clear()
    return [q["method"].split("/")[1] for q in asked], [i["status"] for i in s.items(client, since) if i["type"] in RUN]


def files():
    os.makedirs("built/deep", exist_ok=True)
    for name in ("built/deep/a", "one", "two", "three", "four"):
        open(name, "w").close()
    with open("clean.sh", "w") as file:
        file.write("rm -rf built\n")


def command(words):
    return call("c1", "exec_command", {"cmd": words})


s = Scene("bypass", model="gpt-5.5", more=SERVER)
a = s.app()
seen = {}
for policy in ("never", "on-request"):
    s.step(f"{policy}, no sandbox")
    th = s.thread(a, approvalPolicy=policy, sandbox="danger-full-access")
    files()
    seen[policy, "rm -rf built"] = one(a, th, command("rm -rf built"))
    s.same("rm -rf took the folder away", not os.path.exists("built"), policy == "on-request")
    files()
    for words in ("rm -f one", "rm two", "cd . && rm -rf built"):
        seen[policy, words] = one(a, th, command(words))
    for words in ("env A=1 rm -rf built", "sh clean.sh", "find built -delete"):
        files()
        seen[policy, words] = one(a, th, command(words))
    seen[policy, "git"] = one(a, th, command("git reset --hard"))
    seen[policy, "patch"] = one(
        a, th, patch("p1", f"*** Begin Patch\n*** Add File: by-{policy}.txt\n+x\n*** End Patch\n"))
    seen[policy, "tool"] = one(a, th, call("t1", "save", {"name": policy, "text": "x"}, namespace="mcp__notes"),
                               {"action": "accept", "content": {}})

s.step("next to each other")
for words in FORCED:
    s.same(f"{words}: refused where nobody may be asked, else asked",
           (seen["never", words], seen["on-request", words]), (REFUSED, ASKED))
for words in ("rm two", "sh clean.sh", "find built -delete", "patch"):
    s.same(f"{words}: nobody is asked", (seen["never", words], seen["on-request", words]), (UNASKED, UNASKED))
s.same("git reset --hard: nobody is asked", [seen[policy, "git"][0] for policy in ("never", "on-request")], [[], []])
s.same("an MCP tool that says nothing of itself is asked about, not under never",
       (seen["never", "tool"], seen["on-request", "tool"]), (UNASKED, (["elicitation"], ["completed"])))

s.step("on-request, no sandbox: allowed for this conversation, then the same and another one")
files()
th = s.thread(a, approvalPolicy="on-request", sandbox="danger-full-access")
first = one(a, th, command("rm -rf built"), {"decision": "acceptForSession"})
files()
s.same("the same command is not asked about again, another one is",
       [first, one(a, th, command("rm -rf built")), one(a, th, command("rm -rf one"))], [ASKED, UNASKED, ASKED])

s.step("never, no sandbox, after the person's own rule allows rm -rf")
os.makedirs(f"{CODEX_HOME}/rules", exist_ok=True)
with open(f"{CODEX_HOME}/rules/default.rules", "w") as file:
    file.write('prefix_rule(pattern=["rm", "-rf"], decision="allow")\n')
b = s.app("b")
files()
th = s.thread(b, approvalPolicy="never", sandbox="danger-full-access")
s.same("the person's own rule lets it run", one(b, th, command("rm -rf built")), UNASKED)
s.end()
