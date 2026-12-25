"""Pictures in a message: what the model and the history get of a file, and of one that cannot be read.

Relied on by crates/cm-chat/src/codex/conversation/send.rs, crates/cm-chat/src/codex/rows/said.rs,
apps/desktop/guest/codex/images.py, apps/desktop/guest/codex/pictures.py
"""
from bed.events import message
from bed.pictures import data_url, png
from bed.scene import Scene

s = Scene("images", model="gpt-5.5")
a = s.app()
th = s.thread(a)
SMALL = "/home/lab/work/small.png"
small = png(40, 30)


def seen():
    """The parts of the person's last message as the model got it: the text or the picture."""
    said = [i for i in s.asked()["input"] if i.get("role") == "user"][-1]["content"]
    return [part.get("text") or part.get("image_url") for part in said]


def shown(path, picture):
    """What the model gets of a file: the picture behind its path."""
    return [f'<image name=[Image #1] path="{path}">', picture, "</image>"]


def parts(items):
    """The person's message in an item: of a text its words, of a picture its kind and its place."""
    said = [i for i in items if i["type"] == "userMessage"][-1]["content"]
    return [part["text"] if part["type"] == "text" else (part["type"], part.get("path") or part.get("url"))
            for part in said]


def send(title, given):
    s.step(title)
    s.model.reply(message("I see it", "m"))
    since, turn = s.say(a, th, given)
    s.model.clear()
    return s.items(a, since), turn and turn["status"]


with open(SMALL, "wb") as file:
    file.write(small)
with open("words.png", "w", encoding="utf-8") as file:
    file.write("this is no picture")

items, _ = send("a file on disk, words first", [
    {"type": "text", "text": "what is this"}, {"type": "localImage", "path": SMALL}])
s.same("the model gets the picture of a file, behind its path",
       seen(), ["what is this", *shown(SMALL, data_url(small))])
from_disk = ["what is this", ("localImage", SMALL)]
s.same("the message keeps the path alone", parts(items), from_disk)
items, _ = send("a data address, with detail", [
    {"type": "image", "url": data_url(small), "detail": "original"}, {"type": "text", "text": "and this"}])
as_data = [("image", data_url(small)), "and this"]
s.same("one that another program sent as data stands in the message", parts(items), as_data)

# The app sends neither of these: they are for the sample.
send("a web address (nothing can be fetched here)", [
    {"type": "image", "url": "https://example.com/cat.png"}, {"type": "text", "text": "from the web"}])
send("a relative path", [{"type": "localImage", "path": "small.png"}, {"type": "text", "text": "relative"}])

for title, given in (
        ("a file that is not there", [
            {"type": "localImage", "path": "/home/lab/work/none.png"}, {"type": "text", "text": "missing"}]),
        ("a file that is no picture", [
            {"type": "localImage", "path": "/home/lab/work/words.png"}, {"type": "text", "text": "broken"}]),
        ("a data address that is no picture", [{"type": "image", "url": "data:image/png;base64,aGVsbG8="}])):
    items, status = send(title, given)
    s.check(f"{title}: the turn goes on all the same, and the model gets words in its place",
            status == "completed" and seen() and not any(part.startswith("data:") for part in seen()))

s.step("read again later")
turns = a.result("thread/turns/list", {"threadId": th, "limit": 20, "itemsView": "full"})["data"]
s.same("the history has the path or the data still", [parts(t["items"]) for t in turns[-2:]], [as_data, from_disk])
turns = a.result("thread/turns/list", {
    "threadId": th, "limit": 20, "itemsView": "summary", "deferImages": True})["data"]
kinds = [[part["type"] for part in t["items"][0]["content"]] for t in turns[-2:]]
s.same("asked for without the pictures, it still says where there is one",
       kinds, [["image", "text"], ["text", "localImage"]])
a.ask("thread/images/read", {
    "threadId": th, "turnId": turns[-2]["id"], "itemId": turns[-2]["items"][0]["id"], "index": 0})

s.step("a picture in a message while the turn runs")
s.model.reply(message(" ".join(["slow"] * 60), "m-slow"))
s.model.reply(message("I see it too", "m-steer"))
since, turn = s.say(a, th, "start", wait=False)
a.until("item/agentMessage/delta", since)
a.result("turn/steer", {"threadId": th, "expectedTurnId": turn, "input": [
    {"type": "localImage", "path": SMALL}, {"type": "text", "text": "look here"}]})
a.until("turn/completed", since)
s.same("the turn that runs takes a picture as well", seen(), [*shown(SMALL, data_url(small)), "look here"])
s.end()
