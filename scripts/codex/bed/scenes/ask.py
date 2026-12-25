"""The model asks and waits for the person: in which modes, how the answers count, and what stops the wait.

Relied on by crates/cm-chat/src/codex/asking.rs, crates/cm-chat/src/codex/conversation/cards.rs,
crates/cm-daemon/src/chat_host/codex_turns.rs
"""
import json

from bed.events import call, message
from bed.scene import Scene

MODEL = "gpt-5.5"
ONE = [{"id": "colour", "header": "Colour", "question": "Which colour?", "options": [
    {"label": "Red (Recommended)", "description": "Warm"}, {"label": "Blue", "description": "Cool"}]}]
TWO = ONE + [{"id": "size", "header": "Size", "question": "Which size?", "options": [
    {"label": "Small", "description": "Fits"}, {"label": "Large", "description": "Roomy"}]}]


def mode(kind):
    return {"mode": kind, "settings": {"model": MODEL, "reasoning_effort": None, "developer_instructions": None}}


def ask(call_id, questions):
    return call(call_id, "request_user_input", {"questions": questions}, namespace="message_user")


def told():
    """What the model got back for its last question."""
    found = [i for i in s.asked()["input"] if i.get("type") == "function_call_output"]
    return json.loads(found[-1]["output"])


def read(question):
    """What the app reads of a request: its method, and each question."""
    each = [{**{name: one[name] for name in ("id", "header", "question", "isSecret")},
             "options": [{name: option[name] for name in ("label", "description")} for option in one["options"]]}
            for one in question["params"]["questions"]]
    return question["method"], each


def written(questions):
    """The same of what the model wrote."""
    return "item/tool/requestUserInput", [{**one, "isSecret": False} for one in questions]


def settled(since):
    return [(p["threadId"], p["requestId"]) for p in s.named(a, since, "serverRequest/resolved")]


def end_of(client, since):
    ended = client.until("turn/completed", since)
    return ended and ended["params"]["turn"]["status"]


s = Scene("ask", model=MODEL)
a = s.app()
th = s.thread(a)

s.step("default mode")
s.model.reply(ask("q0", ONE))
s.model.reply(message("I could not ask", "m0"))
_, turn = s.say(a, th, "ask me")
s.check("nobody is asked in default mode, and the turn goes on", not a.open and turn and turn["status"] == "completed")

s.step("plan mode: one question")
s.model.reply(ask("q1", ONE))
s.model.reply(message("Red it is", "m1"))
since, turn = s.say(a, th, "ask me", wait=False, collaborationMode=mode("plan"))
q = a.question()
s.same("the person is asked in plan mode, in the model's words", read(q), written(ONE))
s.same("the request says for which turn", (q["params"]["threadId"], q["params"]["turnId"]), (th, turn))
given = {"answers": {"colour": {"answers": ["Red (Recommended)"]}}}
a.answer(q, given)
s.same("the turn goes on with the answer", end_of(a, since), "completed")
s.same("the option that was picked goes to the model by its label", told(), given)
s.same("the request is said to be settled", settled(since), [(th, q["id"])])

s.step("two questions; one with own words, one left open")
s.model.reply(ask("q2", TWO))
s.model.reply(message("Fine", "m2"))
since, _ = s.say(a, th, "ask me twice", wait=False)
q = a.question()
s.same("several questions come as one request", read(q), written(TWO))
given = {"answers": {"colour": {"answers": ["user_note: something greenish"]}, "size": {"answers": []}}}
a.answer(q, given)
a.until("turn/completed", since)
s.same("own words go to the model as they are, and so does a question left open", told(), given)

s.step("an empty answer")
s.model.reply(ask("q3", ONE))
s.model.reply(message("No answer then", "m3"))
since, _ = s.say(a, th, "ask again", wait=False)
a.answer(a.question(), {"answers": {}})
s.same("an answer to none of the questions holds nothing up",
       (end_of(a, since), told()), ("completed", {"answers": {}}))

s.step("an error instead of an answer")
s.model.reply(ask("q4", ONE))
s.model.reply(message("Went on", "m4"))
since, _ = s.say(a, th, "ask again", wait=False)
q = a.question()
a.send({"id": q["id"], "error": {"code": -32000, "message": "dismissed"}})
s.same("nor does an error in place of the answer", (end_of(a, since), settled(since)), ("completed", [(th, q["id"])]))
s.model.clear()

s.step("the turn is stopped while the question is open")
s.model.reply(ask("q5", ONE))
since, turn = s.say(a, th, "ask again", wait=False)
q = a.question()
a.result("turn/interrupt", {"threadId": th, "turnId": turn})
s.same("a turn that waits for an answer can be stopped", end_of(a, since), "interrupted")
s.same("and its question is withdrawn", settled(since), [(th, q["id"])])
s.model.clear()

s.step("default mode with the feature turned on in thread/start")
on = s.thread(a, config={"features.default_mode_request_user_input": True})
s.model.reply(ask("q6", ONE))
s.model.reply(message("thanks", "m6"))
since, _ = s.say(a, on, "ask me", wait=False)
q = a.question()
s.same("where the settings let it, default mode asks the same way", q and read(q), written(ONE))
if q:
    a.answer(q, {"answers": {"colour": {"answers": ["Blue"]}}})
a.until("turn/completed", since)
s.model.clear()

# The app always turns experiments on: this one is for the sample alone.
s.step("a client that did not turn experiments on")
b = s.app("plain", experimental=False)
plain = s.thread(b, config={"features.default_mode_request_user_input": True})
s.model.reply(ask("q7", ONE))
s.model.reply(message("thanks", "m7"))
since, _ = s.say(b, plain, "ask me", wait=False)
q = b.question()
if q:
    b.answer(q, {"answers": {"colour": {"answers": ["Blue"]}}})
b.until("turn/completed", since)

s.step("read again later")
turns = a.result("thread/turns/list", {"threadId": th, "limit": 9, "itemsView": "full"})["data"]
s.same("the history says how each turn ended", [t["status"] for t in turns], ["interrupted"] + ["completed"] * 5)
s.end()
