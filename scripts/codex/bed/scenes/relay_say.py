"""Through our relay: a sentence, a command approved, one declined, the folder's own questions, a picture.

Relied on by apps/desktop/guest/codex/relay.py, crates/cm-chat/src/codex/conversation/turns.rs,
crates/cm-chat/src/codex/conversation/cards.rs, apps/desktop/guest/codex/images.py
"""
import base64
import os

from bed.daemon import run
from bed.events import call, message
from bed.pictures import png
from bed.scene import HOME, Scene, flow
from bed.relay import MAX_LINE, project, relay

TOLD = ("turn/started", "item/started", "item/commandExecution/requestApproval", "serverRequest/resolved",
        "item/completed", "turn/completed")

s = Scene("relay_say", model="gpt-5.5")
s.server()
folder = project("say", is_repository=True)
images = f"{HOME}/.cache/cm/codex-images/say"
a = relay(s, "a", folder, images=images)


def order(since, methods=TOLD):
    return flow([note for note in a.notes[since:] if note["method"] in methods])


s.step("it joins and shakes hands")
ready = a.told("ready")
s.same("the relay says the server's version and home", [ready["version"], ready["home"]],
       [run("--version").rsplit(" ", 1)[-1], f"{HOME}/.codex"])

s.step("a sentence")
th = s.thread(a, cwd=folder, approvalPolicy="untrusted", sandbox="workspace-write")
s.model.reply(message("hello, 你好 😀", "m1"))
since, turn = s.say(a, th, "hi")
s.same("the answer comes whole", [turn["status"], s.items(a, since, "agentMessage")[0]["text"]],
       ["completed", "hello, 你好 😀"])
s.same("what the person said comes first in its turn", order(since),
       "turn/started → item/started[userMessage] → item/completed[userMessage] → item/started[agentMessage] → "
       "item/completed[agentMessage] → turn/completed")
s.same("the state of the conversation changes just before the turn begins and before it ends",
       order(since, ("turn/started", "thread/status/changed", "turn/completed")),
       "thread/status/changed → turn/started → thread/status/changed → turn/completed")

s.step("a command approved")
s.model.reply(call("c1", "exec_command", {"cmd": "echo yes > approved.txt"}))
s.model.reply(message("done", "m2"))
since, asked, turn = s.drive(a, th, "write", [{"decision": "accept"}])
s.check("a command that needs a yes is asked about, and runs after it",
        len(asked) == 1 and os.path.exists(f"{folder}/approved.txt"))
s.same("the command is told of before the request for it, and its end after the answer", order(since),
       "turn/started → item/started[userMessage] → item/completed[userMessage] → item/started[commandExecution] → "
       "item/commandExecution/requestApproval? → serverRequest/resolved → item/completed[commandExecution] → "
       "item/started[agentMessage] → item/completed[agentMessage] → turn/completed")

s.step("a command declined")
s.model.reply(call("c2", "exec_command", {"cmd": "echo no > declined.txt"}))
s.model.reply(message("all right", "m3"))
since, asked, turn = s.drive(a, th, "write another", [{"decision": "decline"}])
s.check("a command that is declined does not run", len(asked) == 1 and not os.path.exists(f"{folder}/declined.txt"))
s.same("the item of a declined command says so, and the turn goes on to its end",
       [s.items(a, since, "commandExecution")[0]["status"], turn["status"]], ["declined", "completed"])

s.step("the folder's own questions")
a.send({"type": "list_files", "requestId": "f-1", "query": "appr", "limit": 5})
s.same("the relay lists the folder's files", [entry["path"] for entry in a.told("files")["entries"]], ["approved.txt"])
a.send({"type": "repo_info", "requestId": "r-1"})
s.same("the relay knows the repository", a.told("repo_info")["root"], folder)

s.step("a picture")
a.send({"type": "store_image", "id": "p1", "media": "image/png", "data": base64.b64encode(png(8, 8)).decode(),
        "offset": 0, "isLast": True})
stored = a.told("image_stored")
s.model.reply(message("a square", "m4"))
s.say(a, th, [{"type": "text", "text": "what is it"}, {"type": "localImage", "path": stored["path"]}])
parts = [part for item in s.asked()["input"][-1:] for part in item["content"]]
s.check("the model gets a picture that the relay stored", any(
    part["type"] == "input_image" and part["image_url"].startswith("data:image/png") for part in parts))

s.step("the end")
s.same("the relay ends without a word", a.end(), (0, ""))
s.check("the pictures are gone with the relay", not os.path.exists(images))
s.check("no line was longer than the app keeps", a.longest <= MAX_LINE)
s.end()
