"""Records of conversations copied to another CODEX_HOME: what is read of them there, and whether they go on.

Relied on by crates/cm-chat/src/codex/past/official.rs, crates/cm-chat/src/codex/ending.rs,
crates/cm-daemon/src/chat/codex/past.rs
"""
from collections import namedtuple
import glob
import os
import shutil

from bed.events import message
from bed.scene import CODEX_HOME, Scene

Found = namedtuple("Found", "before after hears")
s = Scene("moving", model="gpt-5.5")
a = s.app()


def talk(client, thread, *words):
    ids = []
    for w in words:
        s.model.reply(message(f"answer {w}", "m-" + w))
        ids.append(s.say(client, thread, w)[1]["id"])
    return ids


def of(thread):
    """The records of a conversation."""
    return sorted(f for f in glob.glob(f"{CODEX_HOME}/sessions/**/*.jsonl*", recursive=True) if thread in f)


def words(client, thread):
    """The user's words that the history shows, or why there is none."""
    r = client.ask("thread/turns/list", {"threadId": thread, "limit": 20, "itemsView": "full", "sortDirection": "asc"})
    if "error" in r:
        return r["error"]["message"].replace(thread, "ID")
    return [i["content"][0]["text"] for t in r["result"]["data"] for i in t["items"] if i["type"] == "userMessage"]


def elsewhere(name, taken, thread, folder=None, first=None):
    """A new home that gets only these files: what its server says before the conversation is opened and after, and
    what the model hears next. `folder` is where they are put instead, and then opened by their path."""
    home = f"/home/lab/{name.replace(' ', '-')}"
    os.makedirs(home)
    shutil.copy(f"{CODEX_HOME}/config.toml", home)
    params = {"threadId": thread, "excludeTurns": True}
    for file in taken:
        target = f"{folder.format(home=home)}/{os.path.basename(file)}" if folder else file.replace(CODEX_HOME, home)
        os.makedirs(os.path.dirname(target), exist_ok=True)
        shutil.copy(file, target)
        params.update({"path": target} if folder else {})
    client = s.app(name, env={"CODEX_HOME": home})
    client.result("thread/list", {"limit": 9})
    before, hears = words(client, thread), None
    if first:
        client.result("thread/resume", {"threadId": first, "excludeTurns": True})
    error = client.ask("thread/resume", params).get("error")
    after = error["message"].replace(thread, "ID") if error else words(client, thread)
    if not error:
        s.model.reply(message("still here", "m-x"))
        s.say(client, thread, "go on")
        parts = [p["text"] for i in s.asked()["input"] if i.get("role") == "user" for p in i["content"]]
        hears = [text for text in parts if not text.startswith("<")]
        s.model.clear()
    client.end()
    return Found(before, after, hears)


# At home: a plain one, one gone back, one branched off.
plain = s.thread(a)
talk(a, plain, "p1", "p2", "p3")
a.ask("thread/name/set", {"threadId": plain, "name": "plain one"})
back = s.thread(a)
ids = talk(a, back, "b1", "b2", "b3")
a.result("thread/revert", {"threadId": back, "beforeTurnId": ids[1]})
talk(a, back, "b4")
mother = s.thread(a)
ids = talk(a, mother, "m1", "m2", "m3")
branch = a.result("thread/fork", {"threadId": mother, "lastTurnId": ids[1]})["thread"]["id"]
talk(a, branch, "f1")
s.same("at home every history is whole", [words(a, thread) for thread in (plain, back, mother, branch)],
       [["p1", "p2", "p3"], ["b1", "b4"], ["m1", "m2", "m3"], ["m1", "m2", "f1"]])
a.end()

s.step("a plain one")
found = elsewhere("plain by id", of(plain), plain)
s.check("until it is opened, a record alone has all of its history or none, and no error",
        found.before in ([], ["p1", "p2", "p3"]))
s.same("opened once, it is whole", found.after, ["p1", "p2", "p3"])
s.same("it goes on with all that was said", found.hears, ["p1", "p2", "p3", "go on"])
found = elsewhere("plain by path outside CODEX_HOME", of(plain), plain, folder="/home/lab/loose")
s.same("one that the server does not have is refused in words that the app knows", found[:2],
       ("thread not loaded: ID", "no rollout found for thread id ID"))
# For the sample: the app opens none by its path.
elsewhere("plain by path inside CODEX_HOME", of(plain), plain, folder="{home}/sessions/2026/12/23")

s.step("one that went back, and one branched off")
found = [elsewhere("gone back newest file only", of(back)[-1:], back)]
s.same("with all its records, one that went back goes on with what was said",
       elsewhere("gone back all its files", of(back), back).hears, ["b1", "b4", "go on"])
found.append(elsewhere("branch its own file only", of(branch), branch))
s.check("without the record that it builds on, neither has a history that looks empty or whole: it is an error",
        all(isinstance(said, str) for one in found for said in one[:2]))
s.same("with its mother's record, a branch goes on with her words",
       elsewhere("branch and its mother", of(branch) + of(mother), branch).hears, ["m1", "m2", "f1", "go on"])
# For the sample.
elsewhere("branch after its mother", of(branch) + of(mother), branch, first=mother)
index = glob.glob(f"{CODEX_HOME}/thread_history_*.sqlite*")
found = elsewhere("gone back with thread_history", of(back) + index, back)
s.same("with the index too, the history is whole before anybody opens it, as at home",
       found[:2], (["b1", "b4"], ["b1", "b4"]))
s.end()
