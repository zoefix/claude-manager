"""What the machine's hooks say as a conversation begins and as the person writes reaches the model, and each hears
which conversation it is for. One that ends with 2 turns away what the person wrote: so ours never end so.

Relied on by crates/cm-instance/src/builds/mod.rs, crates/cm-instance/src/builds/guard.py
"""
import json
import os

from bed.events import message
from bed.scene import HOME, Scene

NOTES = f"{HOME}/told.jsonl"
HOOK = f"{HOME}/hook.py"
PROGRAM = f"""import json, os, sys
given = json.load(sys.stdin)
with open({NOTES!r}, "a") as file:
    file.write(json.dumps({{**given, "runtime": bool(os.environ.get("XDG_RUNTIME_DIR"))}}) + "\\n")
event = given["hook_event_name"]
print(json.dumps({{"hookSpecificOutput": {{"hookEventName": event, "additionalContext": "TOLD-BY-" + event}}}}))
"""
EVENTS = ("SessionStart", "UserPromptSubmit")


def managed(command):
    os.makedirs("/etc/codex", exist_ok=True)
    with open("/etc/codex/requirements.toml", "w", encoding="utf-8") as file:
        file.write("[hooks]\n")
        for event in EVENTS:
            hook = f'{{type = "command", command = {json.dumps(command)}, timeout = 10}}'
            file.write(f"{event} = [{{hooks = [{hook}]}}]\n")


def heard():
    """The hooks that ran since the last look, each with the conversation it was told."""
    with open(NOTES, encoding="utf-8") as file:
        found = [json.loads(line) for line in file]
    os.remove(NOTES)
    return [(each["hook_event_name"], each["session_id"]) for each in found]


def say(client, thread):
    """A turn; how often the model has the words of each hook by then."""
    s.model.reply(message("fine", "m"))
    _, ended = s.say(client, thread, "go on")
    asked = str(s.model.asked[-1]["input"])
    return ended and ended["status"], [asked.count(f"TOLD-BY-{event}") for event in EVENTS]


s = Scene("hooks_told", model="gpt-5.5")
with open(HOOK, "w", encoding="utf-8") as file:
    file.write(PROGRAM)
managed(f"python3 -B {HOOK}")
_, path = s.server(env={"XDG_RUNTIME_DIR": "/tmp"})
a = s.join("a", path)

s.step("a conversation begins")
th = s.thread(a)
s.same("the model has the words of both", say(a, th), ("completed", [1, 1]))
s.same("each hook heard which conversation it is", heard(), [(event, th) for event in EVENTS])

s.step("the person writes again")
s.same("only what is said as they write comes anew", say(a, th), ("completed", [1, 2]))
s.same("the same conversation", heard(), [("UserPromptSubmit", th)])

s.step("another conversation")
other = s.thread(a)
s.same("is told on its own", say(a, other), ("completed", [1, 1]))
s.same("under its own name", heard(), [(event, other) for event in EVENTS])

s.step("a hook whose program is not there")
managed("python3 -B /etc/codex/none")
b = s.app("b")
s.model.reply(message("fine", "m"))
asked = len(s.model.asked)
s.say(b, s.thread(b), "go on")
s.same("Python ends with 2, and the model never gets what the person wrote", len(s.model.asked), asked)
managed("python3 -B /etc/codex/none || true")
c = s.app("c")
s.same("told to end well it stops nothing", say(c, s.thread(c)), ("completed", [0, 0]))
s.end()
