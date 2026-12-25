"""What was said before, read as the app does, without opening the conversation: turns from the newest back, the cursors
between the pages, the items of one turn, and how a turn reads that goes on or was stopped.

Relied on by crates/cm-chat/src/codex/past/official.rs, crates/cm-chat/src/codex/past/reader.rs,
crates/cm-chat/src/codex/past/place.rs, crates/cm-daemon/src/chat/codex/past.rs
"""

from bed.events import call, message
from bed.scene import Scene

NEVER = "01a2a25b-0000-7000-8000-000000000000"

s = Scene("history", model="gpt-5.5")
server, path = s.server()
talks, reader = s.join("talks", path), s.join("reader", path)
th = s.thread(talks)


def talk(words, commands=0, thread=None):
    for number in range(commands):
        s.model.reply(call(f"c-{words}-{number}", "exec_command", {"cmd": f"echo {number}"}))
    s.model.reply(message(f"answer {words}", f"m-{words}"))
    return s.say(talks, thread or th, words)[1]["id"]


def page(limit, cursor=None, view="full", thread=None):
    """Turns, the newest first, and the cursor that leads on."""
    params = {"threadId": thread or th, "limit": limit, "itemsView": view, **({"cursor": cursor} if cursor else {})}
    found = reader.result("thread/turns/list", params)
    return found["data"], found["nextCursor"]


def ids(limit, cursor=None, **more):
    return [turn["id"] for turn in page(limit, cursor, **more)[0]]


def behind(turn, thread=None):
    """The cursor behind a turn nobody has one for: that of a page which ends with it (`seek`)."""
    place = ids(100, view="notLoaded", thread=thread).index(turn)
    return page(place + 1, view="notLoaded", thread=thread)[1]


def items(turn, thread=None):
    """One turn's items, a few at a time, and how many rounds that took."""
    found, cursor, rounds = [], None, 0
    while rounds == 0 or cursor:
        params = {"threadId": thread or th, "turnId": turn, "limit": 4, "cursor": cursor}
        answer = reader.result("thread/items/list", params)
        found += [entry["item"] for entry in answer["data"]]
        cursor, rounds = answer["nextCursor"], rounds + 1
    return found, rounds


def newest(thread=None):
    """How the newest turn stands, as it says of itself without its items."""
    turn = page(20, view="notLoaded", thread=thread)[0][0]
    own_root, begun = turn["rootTurnId"] == turn["id"], isinstance(turn["startedAt"], int)
    return turn["id"], turn["status"], own_root, begun, [turn[key] is not None for key in ("completedAt", "durationMs")]


s.step("pages")
made = [talk(f"n{number}", commands=6 if number == 1 else 0) for number in range(7)]
turns = made[::-1]
s.check("a turn's id tells when it began: later ones are greater", made == sorted(made) and all(
    len(turn) == 36 and turn[14] == "7" for turn in made))
first, second = page(3)[1], page(3, page(3)[1])[1]
s.same("they come from the newest back", [ids(3), ids(3, first), ids(3, second)], [turns[:3], turns[3:6], turns[6:]])
s.same("nothing leads on behind the first turn there is", [page(3, second)[1], page(7)[1]], [None, None])

s.step("without their items")
bare, cursor = page(3, view="notLoaded")
s.same("the same turns", [[turn["id"] for turn in bare], [turn["items"] for turn in bare]], [turns[:3], [[]] * 3])
s.same("the cursor leads to the same page, which has its items", [ids(3, cursor), len(page(3, cursor)[0][0]["items"])],
       [turns[3:6], 2])
s.same("a page that ends with a turn leads on right behind it", [ids(2, behind(turn)) for turn in turns[:6]],
       [turns[place + 1:place + 3] for place in range(6)])

s.step("one turn by itself")
whole = next(turn for turn in page(20)[0] if turn["id"] == made[1])["items"]
s.same("what is in it", [item["type"] for item in whole], ["userMessage", *["commandExecution"] * 6, "agentMessage"])
s.same("a few at a time they are the very same", items(made[1]), (whole, 2))
s.same("a turn there is not has none", items(NEVER), ([], 1))

s.step("while a turn goes on")
s.model.reply(call("c-long", "exec_command", {"cmd": "sleep 60", "yield_time_ms": 25000}))
since, running = s.say(talks, th, "slowly", wait=False)
talks.until("item/started", since, where=lambda p: p["item"]["type"] == "commandExecution")
s.becomes("it is the newest, it has begun and has no end", newest, (running, "inProgress", True, True, [False, False]))
s.same("a cursor from before leads to the same page", ids(3, first), turns[3:6])
fork = talks.result("thread/fork", {"threadId": th, "excludeTurns": True})["thread"]["id"]
s.becomes("a fork has it as one that was broken off", lambda: newest(fork),
        (running, "interrupted", True, True, [False, False]))
talks.result("turn/interrupt", {"threadId": th, "turnId": running})
talks.until("turn/completed", since)
s.becomes("one that somebody stopped has an end", newest, (running, "interrupted", True, True, [True, True]))

s.step("a fork")
fork = talks.result("thread/fork", {"threadId": th, "beforeTurnId": running, "excludeTurns": True})["thread"]["id"]
own = talk("only here", thread=fork)
s.same("its turns are its own and, by the same ids, those of its mother", ids(20, thread=fork), [own, *turns])
s.same("a page leads on in it", ids(3, behind(turns[2], fork), thread=fork), turns[3:6])
s.same("the items of its mother's turns are its own", items(made[1], fork), (whole, 2))

s.step("the server started again, and nobody has it open")
talks.end(), reader.end()
server.terminate(), server.wait()
_, path = s.server()
reader = s.join("later", path)
s.same("a cursor from before leads to the same page", ids(3, first), turns[3:6])
reader.result("thread/archive", {"threadId": th})
s.same("in the archive too, and its items are there", [ids(3, first), items(made[1])], [turns[3:6], (whole, 2)])
s.same("to read it does not open it", reader.result("thread/loaded/list", {})["data"], [])

s.step("turns are taken back")
reader.result("thread/unarchive", {"threadId": th})
reader.result("thread/resume", {"threadId": th, "excludeTurns": True})
reader.result("thread/revert", {"threadId": th, "beforeTurnId": made[3]})
s.same("the cursor behind one of them leads to what is left", [ids(20), ids(3, first)], [turns[4:], turns[4:]])
s.end()
