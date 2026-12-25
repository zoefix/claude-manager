"""The person's own config.toml is broken: what our requests hear, and that open conversations go on.

Relied on by crates/cm-chat/src/codex/ending.rs, crates/cm-daemon/src/chat/codex/breakage.rs,
crates/cm-daemon/src/codex/look.rs, crates/cm-instance/src/codex/codex-service
"""
import os
import time

from bed.client import PATIENCE
from bed.events import message
from bed.scene import CODEX_HOME, Scene

s = Scene("bad_config", model="gpt-5.5")
path = f"{CODEX_HOME}/config.toml"
with open(path, encoding="utf-8") as file:
    good = file.read()
FINE = "a key nobody knows"
CASES = {
    "not TOML at all": "this is = = not toml\n" + good,
    "a retired value (approval_policy = untrusted)": 'approval_policy = "untrusted"\n' + good,
    "a value of the wrong kind (model = 5)": good.replace('model = "gpt-5.5"', "model = 5", 1),
    FINE: 'colour_of_the_sky = "blue"\n' + good,
    "an MCP server without a command": good + "\n[mcp_servers.half]\nenabled = true\n",
    "a provider that is not there": good.replace('model_provider = "mock"', 'model_provider = "gone"', 1),
}


def write(words):
    with open(path, "w", encoding="utf-8") as file:
        file.write(words)


def start(name):
    """A server in the usual place and a client of it, or None when it gave up."""
    program, where = s.server()
    end = time.monotonic() + PATIENCE
    while time.monotonic() < end and program.poll() is None:
        if os.path.exists(where):
            try:
                return program, s.join(name, where)
            except (OSError, AssertionError, RuntimeError):
                pass
        time.sleep(0.05)
    return program, None


def stop(program):
    program.terminate()
    program.wait(PATIENCE)


def heard(client, method="thread/start", **params):
    """Whether it opens a conversation; if not, whether it says so in the words the app knows."""
    if method == "thread/start":
        params = {"cwd": "/home/lab/work", "approvalPolicy": "on-request", "sandbox": "read-only"}
    error = client.ask(method, params).get("error")
    if not error:
        return "it opens"
    return "the settings are broken" if error["message"].startswith("failed to load configuration: ") else error


def tells(client, *methods):
    return all("result" in client.ask(method, {}) for method in methods)


program, a = start("a")
th = s.thread(a)
s.model.reply(message("before", "m0"))
s.say(a, th, "one")

for number, (title, words) in enumerate(CASES.items(), 1):
    s.step(title)
    opens = "it opens" if title == FINE else "the settings are broken"
    write(words)
    s.model.reply(message("still here", "m1"))
    _, turn = s.say(a, th, "two")
    s.model.clear()
    s.check("the open conversation goes on", turn and turn["status"] == "completed")
    s.same("what a new one hears", heard(a), opens)
    s.check("who is signed in and the models are told all the same", tells(a, "account/read", "model/list"))
    a.ask("config/read", {"includeLayers": False})
    stop(program)
    program, client = start(f"n{number}")
    if client is None:
        s.check("a server started now gives up, with an error", opens != "it opens" and program.wait(PATIENCE) != 0)
    else:
        s.check("a server started now still tells who is signed in", tells(client, "account/read"))
        s.same("and says the same to a new conversation", heard(client), opens)
        old = heard(client, "thread/resume", threadId=th, excludeTurns=True)
        s.check(f"the old one opens again or hears that too: {old}", old in ("it opens", opens))
        stop(program)
    write(good)
    program, a = start(f"a{number}")
    a.result("thread/resume", {"threadId": th, "excludeTurns": True})

s.step("a file repaired while the server runs")
write(CASES["not TOML at all"])
broken = heard(a)
write(good)
s.same("the same server opens conversations once it is right again",
       (broken, heard(a)), ("the settings are broken", "it opens"))
s.end()
