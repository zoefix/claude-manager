"""Skills: the list for a folder, and that it is told when it changes; what the model gets of one that begins a turn and
what the message keeps of it; and that one told into a running turn never reaches the model.

Relied on by crates/cm-chat/src/codex/slash/skills.rs, crates/cm-chat/src/codex/conversation/skills.rs,
crates/cm-chat/src/codex/conversation/steer.rs, crates/cm-chat/src/codex/rows/said.rs
"""
import os

from bed.events import message
from bed.scene import CODEX_HOME, HOME, WORK, Scene

s = Scene("skills", model="gpt-5.5")


def skill(folder, name, what, body):
    os.makedirs(f"{folder}/{name}")
    path = f"{folder}/{name}/SKILL.md"
    with open(path, "w", encoding="utf-8") as file:
        file.write(f"---\nname: {name}\ndescription: {what}\n---\n\n{body}\n")
    return path


os.makedirs(f"{WORK}/.git")
paths = {
    "tidy-up": skill(f"{CODEX_HOME}/skills", "tidy-up", "Tidies the folder", "BODY-OF-TIDY-UP: sort the files."),
    "ship-it": skill(f"{WORK}/.agents/skills", "ship-it", "Ships the project", "BODY-OF-SHIP-IT: run the release."),
    "of-the-home": skill(f"{HOME}/.agents/skills", "of-the-home", "One in ~/.agents", "BODY-OF-HOME: nothing.")}
os.makedirs(f"{CODEX_HOME}/skills/broken")
with open(f"{CODEX_HOME}/skills/broken/SKILL.md", "w", encoding="utf-8") as file:
    file.write("no front matter at all\n")
a = s.app()


def listed(**params):
    """Those of the scene with their files, among the ones that Codex brings."""
    found = [one for entry in a.result("skills/list", params)["data"] for one in entry["skills"]]
    return {one["name"]: one["path"] for one in found if one["name"] in (*paths, "broken") and one["enabled"]}


def part(name, path=None):
    return {"type": "skill", "name": name, "path": path or paths[name]}


def words(text):
    return {"type": "text", "text": text}


def kept(since):
    """What the message has as an item: a skill by its part, and its words."""
    said = s.items(a, since, "userMessage")[-1]
    return [each["text"] if each["type"] == "text" else each for each in said["content"]]


def times(text):
    """How often the model has this by now."""
    return str(s.model.asked[-1]["input"]).count(text)


s.step("the list")
s.same("the person's, the project's and the home's are listed with their files; one that is broken keeps none back",
       listed(cwds=[WORK]), paths)
s.same("with no folder named it is the server's own", listed(), paths)

s.step("one that begins a turn")
th = s.thread(a)
s.model.reply(message("tidied", "m1"))
since, _ = s.say(a, th, [part("tidy-up"), words("only the pictures")])
s.same("with words: the model gets it and them", (times("BODY-OF-TIDY-UP"), times("only the pictures")), (1, 1))
s.same("the message keeps both", kept(since), [part("tidy-up"), "only the pictures"])
s.model.reply(message("shipped", "m2"))
since, ended = s.say(a, th, [part("ship-it")])
s.same("without words: the same", (ended["status"], times("BODY-OF-SHIP-IT"), kept(since)),
       ("completed", 1, [part("ship-it")]))
s.model.reply(message("fine", "m3"))
since, _ = s.say(a, th, "$tidy-up please")
s.same("by its name among the words, as the terminal does it: the model gets it, the message keeps the words",
       (times("BODY-OF-TIDY-UP"), kept(since)), (2, ["$tidy-up please"]))
s.model.reply(message("fine", "m4"))
_, ended = s.say(a, th, [part("gone", f"{CODEX_HOME}/skills/gone/SKILL.md"), words("do it")])
s.same("one that is gone does no harm: the model gets the words", (ended["status"], times("do it")), ("completed", 1))

s.step("a new one while it runs")
since = a.mark()
paths["newcomer"] = skill(f"{CODEX_HOME}/skills", "newcomer", "A new one", "BODY-OF-NEWCOMER")
s.check("that is told", a.until("skills/changed", since))
s.same("and then listed", listed(cwds=[WORK]), paths)
s.same("also when it is to look anew", listed(cwds=[WORK], forceReload=True), paths)

s.step("told into a running turn")
s.model.reply(message(" ".join(["slow"] * 60), "m5", pause=0.02))
s.model.reply(message("heard", "m6"))
since, turn = s.say(a, th, "take your time", wait=False)
a.until("item/agentMessage/delta", since)
a.result("turn/steer", {"threadId": th, "expectedTurnId": turn, "clientUserMessageId": "steer-1",
                        "input": [part("ship-it"), words("now")]})
a.until("turn/completed", since)
s.same("the message keeps it, but the model never gets it: the app waits for the next turn",
       (kept(since), times("BODY-OF-SHIP-IT")), ([part("ship-it"), "now"], 1))
s.end()
