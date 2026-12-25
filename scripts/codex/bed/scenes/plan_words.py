"""Where the words around a plan stand: in the history what ended first comes first, and only the times tell how they
began; the same for whoever takes the conversation up, and with the next server.

Relied on by crates/cm-chat/src/codex/past/plans.rs, crates/cm-chat/src/codex/past/mod.rs,
crates/cm-chat/src/codex/conversation/history.rs
"""
from bed.events import call, message
from bed.scene import Scene

MODEL = "gpt-5.5"
PAGE = {"excludeTurns": True, "initialTurnsPage": {"limit": 20, "itemsView": "full"}}


def plan(title):
    return f"<proposed_plan>\n# {title}\n\n- Write {title.split()[-1]}.txt\n</proposed_plan>\n"


def way(kind):
    settings = {"model": MODEL, "reasoning_effort": "medium", "developer_instructions": None}
    return {"collaborationMode": {"mode": kind, "settings": settings}, "approvalsReviewer": "user",
            "sandboxPolicy": {"type": "readOnly", "networkAccess": False}, "approvalPolicy": "on-request"}


def asks(title, *replies, kind="plan"):
    s.step(title)
    for reply in replies:
        s.model.reply(reply)
    since, turn = s.say(a, th, title, **way(kind))
    began[turn["id"]] = [i["id"] for i in s.items(a, since, method="item/started")]
    ended[turn["id"]] = [i["id"] for i in s.items(a, since)]


def taken_up(name):
    """The items of each turn, as a client gets them that takes the conversation up."""
    client = s.join(name, path)
    page = client.result("thread/resume", {"threadId": th, **PAGE})["initialTurnsPage"]["data"]
    client.end()
    return [turn["items"] for turn in page]


def is_told(turn):
    """Whether the times tell how the items began, those of one moment aside."""
    at = {item["id"]: item["startedAtMs"] for item in turn["items"]}
    times = [at[each] for each in began[turn["id"]]]
    return times == sorted(times)


s = Scene("plan_words", model=MODEL)
server, path = s.server()
a = s.join("a", path)
th = s.thread(a, approvalPolicy="on-request", sandbox="read-only")
began, ended = {}, {}
asks("words before it", message(f"Before.\n{plan('Add one')}", "m1", pause=0.02))
asks("words on both sides", message(f"Before.\n{plan('Add two')}After.\n", "m2", pause=0.02))
asks("words behind it", message(f"{plan('Add three')}After.\n", "m3", pause=0.02))
asks("no words", message(plan("Add four"), "m4", pause=0.02))
asks("a command between",
     message("Looking.\n", "m5", by_word=False) + call("c1", "exec_command", {"cmd": "echo looked"}),
     message(f"Found it.\n{plan('Add five')}", "m6", pause=0.02))
asks("two of them",
     message(f"First.\n{plan('Add six')}", "m7", pause=0.02) + call("c2", "exec_command", {"cmd": "echo again"}),
     message(f"Better.\n{plan('Add seven')}", "m8", pause=0.02))
asks("thanks", message("Fine.", "m9"), kind="default")

s.step("read again")
page = taken_up("b")
turns = a.result("thread/turns/list", {"threadId": th, "limit": 20, "itemsView": "full"})["data"]
kept = [turn["items"] for turn in turns]
s.same("what ended first comes first", [[item["id"] for item in items] for items in kept],
       [ended[turn["id"]] for turn in turns])
s.check("the times are those they began at", all(map(is_told, turns)))
s.check("whoever takes the conversation up is told the same", page == kept)
a.end()

s.step("the next server")
server.terminate()
server.wait()
server, path = s.server()
s.check("it says the same", taken_up("c") == kept)
s.end()
