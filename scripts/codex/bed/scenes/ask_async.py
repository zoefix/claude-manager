"""The current models ask in passing, inside a message, and go on without an answer; the same way they tell news.

Relied on by crates/cm-chat/src/codex/in_passing.rs, crates/cm-chat/src/codex/rows/said.rs,
crates/cm-chat/src/codex/past/in_passing.rs
"""
from bed.events import call, message
from bed.scene import Scene

s = Scene("ask_async", model="gpt-6.2-sol")
a = s.app()
th = s.thread(a)
QUESTIONS = {"questions": [{"title": "Which colour should the page have?", "options": ["Blue", "Red"]},
                           {"title": "What is it called?"}]}
ASKED = [("Which colour should the page have?", ["Blue", "Red"]), ("What is it called?", [])]
TEXT = "Which colour should the page have?\n- Blue\n- Red\n\nWhat is it called?"


def said(items):
    """What the app reads of each message: its id, its text, and what it asks."""
    return [(i["id"], i["text"], [(q["title"], q["options"] or []) for q in i["questions"] or []])
            for i in items if i["type"] == "agentMessage"]


s.step("the model asks and goes on working")
s.model.reply(call("q1", "request_user_input_async", QUESTIONS))
s.model.reply(message("I go on with blue for now", "m1"))
since, turn = s.say(a, th, "make a page")
first = [("q1", TEXT, ASKED), ("m1", "I go on with blue for now", [])]
s.same("the questions come in a message of the model's, whose text has them too", said(s.items(a, since)), first)
s.check("nobody has to answer: there is no request, and the turn goes to its end",
        not any("id" in note for note in a.notes[since:]) and turn and turn["status"] == "completed")

s.step("a message to the user while working")
s.model.reply(call("n1", "send_message_to_user_async", {"message": "Half way there"}))
s.model.reply(message("Finished", "m2"))
since, _ = s.say(a, th, "Which colour should the page have?\nRed")
second = [("n1", "Half way there", []), ("m2", "Finished", [])]
s.same("news on the way is a message without questions", said(s.items(a, since)), second)

s.step("read again later")
turns = a.result("thread/turns/list", {"threadId": th, "limit": 9, "itemsView": "full"})["data"]
s.same("the history has all of it as it was said", [said(t["items"]) for t in turns], [second, first])
s.end()
