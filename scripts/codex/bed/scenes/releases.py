"""A home goes from another release to this one, and back when this one does not do: the conversations are all there and
go on, and the list of them is not made anew, which would keep the service from listening for as long as that takes.

Relied on by crates/cm-instance/src/codex/release.rs, crates/cm-instance/src/codex/codex-renew,
crates/cm-instance/src/codex/service.rs
"""
import os

from bed.events import message
from bed.scene import CODEX_HOME, Scene

THIS, OTHER = "/opt/codex", "/opt/codex-before"  # the same one, unless another is given

s = Scene("releases", model="gpt-5.5")


def starts(release, name):
    """A server of that release, with somebody who is connected."""
    program, path = s.server(env={"PATH": f"{release}/bin:{release}/codex-path:/usr/bin:/bin"})
    client = s.join(name, path)
    s.same("it is that release that listens", os.readlink(f"/proc/{program.pid}/exe"), f"{release}/bin/codex")
    return program, client


def leaves(program, client):
    client.end()
    program.terminate()
    program.wait()


def lists():
    return {name for name in os.listdir(CODEX_HOME) if name.endswith(".sqlite")}


s.step("the other release begins")
program, a = starts(OTHER, "a")
kept, away = s.thread(a), s.thread(a)
for thread in (kept, away):
    s.model.reply(message("fine", f"m-{thread}"))
    s.say(a, thread, "first")
a.result("thread/name/set", {"threadId": kept, "name": "The report"})
a.result("thread/archive", {"threadId": away})
leaves(program, a)
before = lists()

said = ["first"]
for title, release, words in (("this one takes over", THIS, "second"), ("the other one is taken back", OTHER, "third"),
                              ("this one once more", THIS, "fourth")):
    s.step(title)
    program, a = starts(release, words)
    found = [[(row["id"], row["name"]) for row in a.result("thread/list", {"archived": archived})["data"]]
             for archived in (False, True)]
    s.same("it lists what there is, with the name, and what is archived", found,
           [[(kept, "The report")], [(away, None)]])
    a.result("thread/resume", {"threadId": kept, "excludeTurns": True})
    s.model.reply(message("fine", f"m-{words}"))
    _, ended = s.say(a, kept, words)
    said.append(words)
    heard = str(s.model.asked[-1]["input"])
    s.same("the conversation goes on, and the model knows what was said",
           [ended["status"], [each for each in said if each not in heard]], ["completed", []])
    leaves(program, a)
s.same("each has its list in the same files", lists(), before)
s.end()
