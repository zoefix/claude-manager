"""An answer to questions that do not wait, in the official app's own form: it is a message like any other.

Relied on by crates/cm-chat/src/codex/in_passing.rs, crates/cm-chat/src/codex/conversation/in_passing.rs,
crates/cm-chat/src/codex/conversation/steer.rs, crates/cm-chat/src/codex/past/in_passing.rs
"""
import json

from bed.events import call, message
from bed.scene import Scene

s = Scene("ask_async_reply", model="gpt-6.2-sol")
a = s.app()
th = s.thread(a)
COLOUR = "Which colour should the page have?"
NAME = "What is it called?"
QUESTIONS = {"questions": [{"title": COLOUR, "options": ["Blue", "Red"]}, {"title": NAME}]}
TAG = "send_user_message_question_reply"


def reply(*answers):
    said = [{"questionItemId": item, "question": question, "answer": answer} for item, question, answer in answers]
    return f"<{TAG}>{json.dumps(said, ensure_ascii=False)}</{TAG}>"


def person(items):
    """The person's messages: the key each was sent with, and its words."""
    said = [i for i in items if i["type"] == "userMessage"]
    return [(i["clientId"], "".join(part["text"] for part in i["content"])) for i in said]


def asked(items):
    """What the model asks: by which id, the words of the message, and the questions."""
    return [(i["id"], i["text"], [(q["title"], q["options"] or []) for q in i["questions"]])
            for i in items if i.get("questions")]


def written(item, questions):
    """The same, as the app expects it of `questions`."""
    each = [(q["title"], q.get("options", [])) for q in questions]
    return item, "\n\n".join("\n- ".join([title, *options]) for title, options in each), each


def told():
    """The person's last words as the model got them."""
    return [p.get("text", "") for i in s.asked()["input"] if i.get("role") == "user" for p in i["content"]][-1]


s.step("asked, and answered once the turn is over")
s.model.reply(call("q1", "request_user_input_async", QUESTIONS))
s.model.reply(message("I go on with blue for now", "m1"))
since, _ = s.say(a, th, "make a page")
questions = asked(s.items(a, since))
s.same("the message that asks goes by the id of the call", questions, [written("q1", QUESTIONS["questions"])])
s.model.reply(message("Red it is", "m2"))
first = reply(("q1", COLOUR, "Red"), ("q1", NAME, 'Ada "the page"'))
since, _ = s.say(a, th, first, clientUserMessageId="key-1")
s.same("the answer comes back as a message, with its key and word for word",
       person(s.items(a, since)), [("key-1", first)])
s.same("the model reads it word for word", told(), first)

s.step("asked, and answered while the turn runs")
again = [{"title": "Go on?", "options": ["Yes", "No"]}]
s.model.reply(call("q1", "request_user_input_async", {"questions": again}))
s.model.reply(message(" ".join(["slow"] * 60), "m3", pause=0.02))
s.model.reply(message("Then I do", "m4"))
since, turn = s.say(a, th, "again", wait=False)
a.until("item/agentMessage/delta", since)
second = reply(("q1", "Go on?", "Yes"))
steered = a.result("turn/steer", {"threadId": th, "expectedTurnId": turn, "clientUserMessageId": "key-2",
                                  "input": [{"type": "text", "text": second}]})
a.until("turn/completed", since)
s.same("the turn that runs takes the answer", steered["turnId"], turn)
s.same("it comes back in that turn, with its key", person(s.items(a, since)), [(None, "again"), ("key-2", second)])
s.same("the model reads it at its next step", told(), second)
questions += asked(s.items(a, since))

s.step("one without options, one with many, one with none at all")
for title, given in (("no options", [{"title": "Your name?"}]),
                     ("seven", [{"title": "Which?", "options": [str(n) for n in range(7)]}]),
                     ("one option", [{"title": "Fine?", "options": ["Yes"]}]),
                     ("five questions", [{"title": f"Q{n}?"} for n in range(5)]), ("none", [])):
    s.model.reply(call("q9", "request_user_input_async", {"questions": given}))
    s.model.reply(message("ok", "m5"))
    since, _ = s.say(a, th, title)
    now = asked(s.items(a, since))
    s.same(f"{title}: the text of the message is its questions, a line for each option", now,
           [written("q9", given)] if given else [])
    questions += now

s.step("read again later, by another server")
a.end()
b = s.app("b")
got = b.result("thread/resume", {
    "threadId": th, "excludeTurns": True, "initialTurnsPage": {"limit": 20, "itemsView": "full"}})
kept = [i for t in reversed(got["initialTurnsPage"]["data"]) for i in t["items"]]
s.same("the history has every question as it was asked", asked(kept), questions)
s.same("and every answer with its key", [p for p in person(kept) if p[0]], [("key-1", first), ("key-2", second)])
# For the sample: it follows the answer.
b.until("thread/goal/cleared")
s.end()
