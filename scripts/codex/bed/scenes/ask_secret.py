"""A question the model marks as secret: how it arrives, and where its answer is found afterwards.

Relied on by crates/cm-chat/src/codex/asking.rs, crates/cm-chat/src/codex/conversation/cards.rs,
apps/desktop/src/features/claudeChat/question/SecretWords.tsx
"""
import json
import os

from bed.events import call, message
from bed.scene import HOME, WORK, Scene

MODEL = "gpt-5.5"
SECRET = "zebra-4417-lantern"
TOKEN = {"id": "token", "header": "Token", "question": "Which token?", "isSecret": True, "options": [
    {"label": "None", "description": "Go on without"}, {"label": "Later", "description": "Ask again"}]}
COLOUR = {"id": "colour", "header": "Colour", "question": "Which colour?", "options": [
    {"label": "Red", "description": "Warm"}, {"label": "Blue", "description": "Cool"}]}
ASKS = {"features.default_mode_request_user_input": True}


def ask(call_id, *questions):
    return call(call_id, "request_user_input", {"questions": questions}, namespace="message_user")


def told():
    found = [i for i in s.asked()["input"] if i.get("type") == "function_call_output"]
    return json.loads(found[-1]["output"])


def holds(value):
    return SECRET in json.dumps(value, ensure_ascii=False)


def files():
    """The files that hold the answer, their folders named without what differs each time."""
    found = set()
    for top in (HOME, WORK):
        for folder, _, names in os.walk(top):
            for name in names:
                path = os.path.join(folder, name)
                try:
                    with open(path, "rb") as file:
                        if SECRET.encode() in file.read():
                            found.add(os.path.relpath(path, HOME).split("/20")[0])
                except OSError:
                    pass
    return sorted(found)


s = Scene("ask_secret", model=MODEL)
a = s.app()
th = s.thread(a, config=ASKS)

s.step("one secret question")
s.model.reply(ask("q1", TOKEN))
s.model.reply(message("Thank you", "m1"))
since, _ = s.say(a, th, "ask me", wait=False)
q = a.question()
s.same("it arrives marked as secret, its options with it",
       [(x["isSecret"], [o["label"] for o in x["options"]]) for x in q["params"]["questions"]],
       [(True, ["None", "Later"])])
given = {"answers": {"token": {"answers": [f"user_note: {SECRET}"]}}}
a.answer(q, given)
a.until("turn/completed", since)
s.same("the model is told the answer as it was given", told(), given)
s.check("no message to the client holds it", not any(holds(note) for note in a.notes[since:]))

s.step("a secret one beside another")
s.model.reply(ask("q2", COLOUR, TOKEN))
s.model.reply(message("Fine", "m2"))
since, _ = s.say(a, th, "ask me twice", wait=False)
q = a.question()
s.same("each question says for itself whether it is one", [(x["id"], x["isSecret"]) for x in q["params"]["questions"]],
       [("colour", False), ("token", True)])
a.answer(q, {"answers": {"colour": {"answers": ["Blue"]}, "token": {"answers": [f"user_note: {SECRET}"]}}})
a.until("turn/completed", since)

s.step("read again later")
turns = a.result("thread/turns/list", {"threadId": th, "limit": 9, "itemsView": "full"})
thread = a.result("thread/read", {"threadId": th, "includeTurns": True})
s.check("the conversation read again has nothing of it",
        len(turns["data"]) == 2 and not holds(turns) and not holds(thread))
s.same("the official record alone keeps it, as the card says", files(), [".codex/sessions"])
s.end()
