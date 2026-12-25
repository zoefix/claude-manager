"""Through our relay: the pictures of old messages, read back out of the official record with their files gone.
How it keeps them is its own affair (`codex features list`: rollout_image_blobs, local_thread_store_compression).

Relied on by apps/desktop/guest/codex/pictures.py, crates/cm-daemon/src/chat/codex/old_images.rs
"""
import base64
import itertools
import os

from bed.events import message
from bed.pictures import png
from bed.scene import HOME, Scene
from bed.relay import MAX_LINE, project, relay

s = Scene("relay_pictures", model="gpt-5.5")
s.server()
folder = project("pictures")
images = f"{HOME}/.cache/cm/codex-images/pictures"
numbers = itertools.count(1)
ONE, TWO, STEERED, LARGE = png(40, 30), png(20, 10), png(5, 5), png(700, 700, noise=True)
OUTSIDE = f'{folder}/a "photo" & <b> 照片.png'


def words(text):
    return {"type": "text", "text": text}


def attached(path, data=None):
    if data is not None:
        with open(path, "wb") as file:
            file.write(data)
    return {"type": "localImage", "path": path}


def store(client, key, data):
    """The picture as the app hands it over: by its path once it is a file."""
    text, since = base64.b64encode(data).decode(), len(client.own)
    pieces = range(0, len(text), 512 * 1024)
    for start in pieces:
        client.send({"type": "store_image", "id": key, "media": "image/png", "offset": start * 3 // 4,
                     "data": text[start : start + 512 * 1024], "isLast": start == pieces[-1]})
    return attached(client.told("image_stored", since=since)["path"])


def read(client, thread, reference, index=0):
    """One old picture, put together as the app does it; None when it cannot be had."""
    request, since = f"p-{next(numbers)}", len(client.own)
    client.send({"type": "read_image", "requestId": request, "id": thread, "ref": reference, "index": index})

    def mine():
        return [each for each in client.own[since:] if each.get("requestId") == request]

    client.wait(lambda: any(each["type"] != "history_image_chunk" for each in mine()))
    *pieces, end = mine()
    if end["type"] == "history_failed":
        return None
    assert (end["type"], end["chunks"], end["mediaType"]) == ("history_image_end", len(pieces), "image/png"), end
    return base64.b64decode("".join(piece["data"] for piece in pieces), validate=True)


def turns(client, thread):
    """The turns, the oldest first."""
    asked = {"threadId": thread, "limit": 20, "itemsView": "full"}
    return client.result("thread/turns/list", asked)["data"][::-1]


def messages(client, thread):
    """The ids of what the person said, the oldest first."""
    said = [item for turn in turns(client, thread) for item in turn["items"]]
    return [item["id"] for item in said if item["type"] == "userMessage"]


a = relay(s, "a", folder, images=images)
th = s.thread(a, cwd=folder)
s.step("two of the app's own with words between")
s.model.reply(message("I see them", "m1"))
s.say(a, th, [store(a, "img-one", ONE), words("first"), store(a, "img-two", TWO), words("second")])
s.step("one attached in a terminal, one that cannot be read, one that is not there, a large one")
s.model.reply(message("I see two", "m2"))
broken, missing = attached(f"{folder}/broken.png", ONE[:40]), attached(f"{folder}/missing.png")
s.say(a, th, [attached(OUTSIDE, TWO), broken, missing, store(a, "img-large", LARGE), words("four of them")])
s.step("one said into a turn that runs")
s.model.reply(message(" ".join(["slow"] * 60), "m3"))
s.model.reply(message("I see it too", "m4"))
since, turn = s.say(a, th, [store(a, "img-opening", TWO), words("start")], wait=False)
a.until("item/agentMessage/delta", since)
steer = [store(a, "img-steered", STEERED), words("look")]
a.result("turn/steer", {"threadId": th, "expectedTurnId": turn, "input": steer})
a.until("turn/completed", since)
a.end()
os.remove(OUTSIDE)
s.check("no file of a picture is left", not os.path.exists(images))

s.step("another relay reads them out of the record")
b = relay(s, "b", folder, images=images)
b.result("thread/resume", {"threadId": th, "excludeTurns": True})
first, second, opening, steered = messages(b, th)
opened = [each["id"] for each in turns(b, th)]
named = [read(b, th, f"img-{name}") for name in ("one", "two", "steered")]
s.check("by their own names", named == [ONE, TWO, STEERED])
placed = [read(b, th, *at) for at in ((first, 0), (first, 1), (steered, 0))]
s.check("by their message and place", placed == [ONE, TWO, STEERED])
# Who goes back to a message names it by the turn that it opened.
back = [read(b, th, *at) for at in ((opened[0], 0), (opened[0], 1), (opened[1], 3), (opened[2], 0))]
s.check("by the turn that their message opened", back == [ONE, TWO, LARGE, TWO])
s.check("never one said into that turn later", read(b, th, opened[2], 1) is None)
s.check("attached in a terminal, whatever its name", read(b, th, second, 0) == TWO)
unseen = [read(b, th, second, at) for at in (1, 2)]
s.check("what the model was not shown is none, and shifts no other", unseen == [None, None])
s.check("a large one comes in pieces", read(b, th, second, 3) == read(b, th, "img-large") == LARGE)
absent = [read(b, th, *at) for at in (("img-three", 0), (first, 2), (steered, 9))]
s.check("what there is not is none", absent == [None] * 3)

s.step("in a copy, and in what is set aside")
copy = b.result("thread/fork", {"threadId": th, "excludeTurns": True})["thread"]["id"]
s.model.reply(message("I see it here", "m5"))
s.say(b, copy, [store(b, "img-copy", STEERED), words("in the copy")])
s.check("a copy keeps the ids", messages(b, copy)[:4] == [first, second, opening, steered])
s.check("and those of the turns", [each["id"] for each in turns(b, copy)][:3] == opened)
s.check("by the turn in the copy too", [read(b, copy, turn, 0) for turn in opened[::2]] == [ONE, TWO])
s.check("what was said before it was made", [read(b, copy, first, 1), read(b, copy, "img-large")] == [TWO, LARGE])
s.check("and after, but not in the other", [read(b, copy, "img-copy"), read(b, th, "img-copy")] == [STEERED, None])
b.result("thread/archive", {"threadId": th})
s.check("set aside, for both", [read(b, th, first, 0), read(b, copy, first, 0)] == [ONE, ONE])
s.check("by the turn as well", [read(b, th, opened[0], 1), read(b, copy, opened[0], 1)] == [TWO, TWO])
b.end()
s.check("no line was longer than the app keeps", max(a.longest, b.longest) <= MAX_LINE)
s.end()
