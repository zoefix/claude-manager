"""Large pictures, by their sides and in bytes: none is refused, and the model gets each as a picture.

Relied on by apps/desktop/guest/codex/images.py, crates/cm-daemon/src/chat/images/mod.rs
"""
from bed.events import message
from bed.pictures import data_url, from_data_url, png, size
from bed.scene import Scene

s = Scene("image_sizes", model="gpt-5.5")
a = s.app()


def got(part):
    """The sides of the picture that the model gets of `part`; none when it gets no picture."""
    th = s.thread(a)
    s.model.reply(message("I see it", "m"))
    _, turn = s.say(a, th, [part])
    said = [p.get("image_url") for i in s.asked()["input"] if i.get("role") == "user" for p in i["content"]]
    pictures = [size(from_data_url(url)) for url in said if url]
    return pictures[0] if turn and turn["status"] == "completed" and pictures else None


for width, height in ((5000, 1000), (9000, 1000), (4000, 4000)):
    path = f"/home/lab/work/{width}x{height}.png"
    with open(path, "wb") as file:
        file.write(png(width, height))
    each = []
    for detail in (None, "high", "low"):
        part = {"type": "localImage", "path": path}
        each.append(got({**part, "detail": detail} if detail else part))
    s.check(f"the model gets a picture of {width} x {height}: {each[0]}", all(each))
heavy = png(2600, 2600, noise=True)
with open("heavy.png", "wb") as file:
    file.write(heavy)
s.same("one of 20 MB goes whole", got({"type": "localImage", "path": "/home/lab/work/heavy.png"}), (2600, 2600))
# For the sample: the app never sends a picture as data. The server can take long over this one.
since, _ = s.say(a, s.thread(a), [{"type": "image", "url": data_url(heavy)}], wait=False)
a.until("item/completed", since)
s.end()
