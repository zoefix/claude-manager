"""A picture told into a running turn, together with words: the model sees both at its next step, and the message has
them.

Relied on by crates/cm-chat/src/codex/conversation/steer.rs, crates/cm-chat/src/codex/rows/said.rs
"""
from bed.events import call, message
from bed.pictures import data_url, png
from bed.scene import WORK, Scene

s = Scene("told_picture", model="gpt-5.5")
path = f"{WORK}/small.png"
with open(path, "wb") as file:
    file.write(png(40, 30))
a = s.app()
th = s.thread(a)

s.model.reply(call("c1", "exec_command", {"cmd": "sleep 1"}))
s.model.reply(message("Seen.", "m1"))
since, turn = s.say(a, th, "go on", wait=False)
a.until("item/started", since, where=lambda p: p["item"]["type"] == "commandExecution")
a.result("turn/steer", {"threadId": th, "expectedTurnId": turn, "clientUserMessageId": "told-1", "input": [
    {"type": "localImage", "path": path}, {"type": "text", "text": "like this"}]})
s.check("the turn goes on to its end", a.until("turn/completed", since))
last = [item for item in s.asked()["input"] if item.get("role") == "user"][-1]["content"]
s.same("the model has the picture and the words",
       [part.get("image_url") or part["text"] for part in last],
       [f'<image name=[Image #1] path="{path}">', data_url(png(40, 30)), "</image>", "like this"])
kept = s.items(a, since, "userMessage")[-1]["content"]
s.same("the message has the path and the words",
       [part.get("path") or part["text"] for part in kept], [path, "like this"])
s.end()
