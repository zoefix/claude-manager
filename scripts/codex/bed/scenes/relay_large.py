"""Through our relay: a line of five megabytes, ten thousand quick lines, a file of three megabytes. A second client,
joined to the server itself, hears the same conversation: what it hears is what there was to hear.

Relied on by apps/desktop/guest/codex/outbox.py, crates/cm-chat/src/codex/conversation/mend.rs,
crates/cm-chat/src/codex/wire.rs
"""
import json

from bed.events import call, message, patch
from bed.scene import Scene
from bed.relay import MAX_LINE, project, relay

s = Scene("relay_large", model="gpt-5.5")
_, where = s.server()
folder = project("large")
a = relay(s, "a", folder)
th = s.thread(a, cwd=folder)
s.model.reply(message("hello", "m0"))
s.say(a, th, "hi")  # nobody else can join it before something was said
direct = s.join("direct", where)
direct.result("thread/resume", {"threadId": th, "excludeTurns": True})


def is_same(relayed, heard):
    """Whether a message came as it was sent: whole, or cut where and as it says."""
    if "_cut" not in relayed:
        return relayed == heard
    relayed, heard = json.loads(json.dumps(relayed)), json.loads(json.dumps(heard))
    for cut in relayed.pop("_cut"):
        *steps, last = [int(step) if step.isdigit() else step for step in cut["at"].split("/")[1:]]
        inner, outer = relayed, heard
        for step in steps:
            inner, outer = inner[step], outer[step]
        kept, whole = inner.pop(last), outer.pop(last)
        head = 2 * len(kept) // 3
        ends = whole[:head] + whole[len(whole) - (len(kept) - head):]
        if len(whole) != cut["total"] or len(kept) >= len(whole) or ends != kept:
            return False
    return relayed == heard


def turn(words, *answers):
    for answer in answers:
        s.model.reply(answer)
    a.longest, mark = 0, direct.mark()
    since, ended = s.say(a, th, words)
    s.check(f"{words}: the turn ends well, with no line longer than the app keeps",
            ended and ended["status"] == "completed" and a.longest <= MAX_LINE)
    direct.until("turn/completed", mark)
    ours, theirs = ([note for note in client.notes[start:] if note["method"].startswith(("turn/", "item/"))]
                    for client, start in ((a, since), (direct, mark)))
    s.check(f"{words}: every message of the turn comes, in order and as it was",
            len(ours) == len(theirs) and all(map(is_same, ours, theirs)))
    return since


def cuts(since):
    """What the relay cut of the last turn: in which message, and where."""
    return [(note["method"], cut["at"]) for note in a.notes[since:] for cut in note.get("_cut", ())]


s.step("five megabytes on one line")
command = "head -c 5242880 /dev/zero | tr '\\0' 'x'"
since = turn("one long line", call("c1", "exec_command", {"cmd": command, "yield_time_ms": 20000}),
             message("done", "m1"))
item = s.items(a, since, "commandExecution")[0]
s.same("the end of the command is told, only its output is cut", [item["status"], item["exitCode"], cuts(since)],
       ["completed", 0, [("item/completed", "/params/item/aggregatedOutput")]])

s.step("control characters, six bytes each as JSON")
command = "head -c 3000000 /dev/zero | tr '\\0' '\\033'"
since = turn("escapes", call("c2", "exec_command", {"cmd": command, "yield_time_ms": 20000}), message("done", "m2"))
s.same("an output of control characters is cut too", cuts(since), [("item/completed", "/params/item/aggregatedOutput")])

s.step("ten thousand lines, quickly but not at once")
program = ("import sys,time\nfor i in range(10000):\n    sys.stdout.write(f'line {i}\\n'); sys.stdout.flush()\n"
           "    if i % 50 == 0: time.sleep(0.01)")
since = turn("many lines", call("c3", "exec_command", {"cmd": f"python3 -c \"{program}\"", "yield_time_ms": 20000}),
             message("done", "m3"))
output = s.items(a, since, "commandExecution")[0]["aggregatedOutput"].replace("\r", "")
s.check("the end of the command has every line, though not every one came as a piece",
        output == "".join(f"line {i}\n" for i in range(10000)))

s.step("a new file of three megabytes")
body = "\n".join("+" + "y" * 99 for _ in range(30000))
since = turn("a large file", patch("c4", f"*** Begin Patch\n*** Add File: large.txt\n{body}\n*** End Patch"),
             message("done", "m4"))
s.same("a large change is cut wherever it is told of", set(cuts(since)), {
    ("item/started", "/params/item/changes/0/diff"), ("item/completed", "/params/item/changes/0/diff"),
    ("turn/diff/updated", "/params/diff")})

s.step("its history, a page of every turn")
a.longest = 0
page = a.ask("thread/turns/list", {"threadId": th, "limit": 20, "itemsView": "full"})
s.check("a page of the history comes, no longer than the app keeps",
        "result" in page and len(page["result"]["data"]) == 5 and a.longest <= MAX_LINE)
s.same("only the large change is cut in the page",
       [cut["at"] for cut in page["_cut"]], ["/result/data/0/items/1/changes/0/diff"])
s.same("the history keeps the first 64 KiB of an output", [
    len(item["aggregatedOutput"]) for each in page["result"]["data"] for item in each["items"]
    if item["type"] == "commandExecution"], [64 * 1024] * 3)
s.end()
