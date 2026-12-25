"""Settings for the whole machine in /etc/codex, which the app writes: that they work, that the user's own file goes
before them field by field, and what the managed limits forbid.

Relied on by crates/cm-instance/src/codex/settings.rs, crates/cm-instance/src/codex/settings.py,
crates/cm-daemon/src/mcp/codex/theirs.rs
"""
import os
import shutil

from bed.events import message
from bed.model import tools
from bed.scene import Scene

s = Scene("system_config", model="gpt-5.5")
SERVER = {"command": "python3", "args": ["-B", "/bed/bed/mcp_server.py"]}
MACHINE = """check_for_update_on_startup = false
project_doc_fallback_filenames = ["CLAUDE.md"]

[tools.update_plan]
enabled = true

[mcp_servers.x]
command = "python3"
args = ["-B", "/bed/bed/mcp_server.py"]
"""
os.makedirs("/etc/codex", exist_ok=True)
open("CLAUDE.md", "w").write("RULES-FROM-CLAUDE-MD\n")
open("OTHER.md", "w").write("RULES-FROM-OTHER-MD\n")


def write(name, text):
    with open(f"/etc/codex/{name}", "w", encoding="utf-8") as file:
        file.write(text)


def look(title):
    """What a new conversation really has, from the model's own point of view: whether it can write a plan, whose
    rules it was given, its MCP servers and which are on. And the layers its settings are put together from."""
    s.step(title)
    a = s.app(title[:12])
    read = a.result("config/read", {"includeLayers": True, "cwd": "/home/lab/work"})
    layers = {layer["name"]["type"]: layer["config"] for layer in read["layers"]}
    th = s.thread(a)
    s.model.reply(message("ok", "m"))
    s.say(a, th, "hi")
    text = str(s.asked()["input"])
    rules = [name for name in ("CLAUDE", "OTHER", "AGENTS") if f"RULES-FROM-{name}-MD" in text]
    listed = a.result("mcpServerStatus/list", {"threadId": th})["data"]
    servers = {each["name"]: each["runtimeStatus"] != "disabled" for each in listed}
    return a, th, ("update_plan" in tools(s.model.asked[-1]), rules, servers), layers


_, _, has, _ = look("nothing for the machine")
s.same("without /etc/codex a conversation has none of it", has, (False, [], {}))

write("config.toml", MACHINE)
_, _, has, layers = look("/etc/codex/config.toml only")
s.same("all of it works from /etc/codex/config.toml", has, (True, ["CLAUDE"], {"x": True}))
s.same("config/read tells what is in that file as the layer `system`, with its servers as they are written",
       layers["system"].get("mcp_servers"), {"x": SERVER})

s.configure(top='check_for_update_on_startup = true\nproject_doc_fallback_filenames = ["OTHER.md"]\n', more="""
[tools.update_plan]
enabled = false

[mcp_servers.x]
enabled = false

[mcp_servers.mine]
command = "python3"
args = ["-B", "/bed/bed/mcp_server.py"]
""")
_, _, has, layers = look("the user's own config.toml says otherwise")
s.same("the user's own file wins field by field, and can turn a server of the machine's off",
       has, (False, ["OTHER"], {"mine": True, "x": False}))
s.same("config/read keeps the user's file and that of the machine apart",
       [layers["user"].get("mcp_servers"), layers["system"].get("mcp_servers")],
       [{"x": {"enabled": False}, "mine": SERVER}, {"x": SERVER}])
s.configure()

open("AGENTS.md", "w").write("RULES-FROM-AGENTS-MD\n")
_, _, has, _ = look("an AGENTS.md lies next to CLAUDE.md")
os.remove("AGENTS.md")
s.same("an AGENTS.md is read in place of the CLAUDE.md beside it", has, (True, ["AGENTS"], {"x": True}))

write("requirements.toml", 'allowed_approvals_reviewers = ["user"]\nallow_remote_control = false\n')
a, th, _, _ = look("requirements.toml: only the user may approve, no remote control")
wanted = a.result("configRequirements/read")["requirements"]
s.same("both limits of requirements.toml are taken",
       [wanted["allowedApprovalsReviewers"], wanted["allowRemoteControl"]], [["user"], False])
opened = a.ask("thread/start", {"cwd": "/home/lab/work", "approvalsReviewer": "auto_review"})
s.same("a conversation that asks for another reviewer opens, with the user as its reviewer",
       (opened.get("result") or {}).get("approvalsReviewer"), "user")
hi = [{"type": "text", "text": "x"}]
for method, params in (
        ("turn/start", {"threadId": th, "input": hi, "approvalsReviewer": "auto_review"}),
        ("thread/settings/update", {"threadId": th, "approvalsReviewer": "auto_review"}),
        ("remoteControl/enable", {})):
    s.check(f"{method} beyond the limits is refused", "error" in a.ask(method, params))
s.configure(top='approvals_reviewer = "auto_review"\n')
b = s.app("asks")
opened = b.ask("thread/start", {"cwd": "/home/lab/work"})
s.same("the user's own file does not get around the limits",
       (opened.get("result") or {}).get("approvalsReviewer"), "user")
shutil.rmtree("/etc/codex")
s.end()
