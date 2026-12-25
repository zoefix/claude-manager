"""Two clients on one conversation: what one of them hears of a turn it did not start, and what it may do to it.

Relied on by crates/cm-chat/src/codex/conversation/turns.rs, crates/cm-chat/src/codex/conversation/send.rs,
crates/cm-chat/src/codex/conversation/cards.rs, crates/cm-chat/src/codex/controls/mod.rs
"""
import time

from bed.events import call, message
from bed.scene import Scene

s = Scene("engine_foreign_turn", model="gpt-5.5")
_, path = s.server()
a = s.join("a", path)
b = s.join("b", path)
th = s.thread(a)
s.model.reply(message("hello", "m0"))
s.say(a, th, "hello", clientUserMessageId="a-0")
b.result("thread/resume", {"threadId": th, "excludeTurns": True})
time.sleep(0.3)


def start(words, mine=None, **more):
    fields = {"threadId": th, "input": [{"type": "text", "text": words}], **more}
    return {**fields, "clientUserMessageId": mine} if mine else fields


def slow(item_id):
    return message(" ".join(f"w{i}" for i in range(60)), item_id, pause=0.03)


def over(client, since):
    ended = client.until("turn/completed", since, where=lambda p: p["threadId"] == th)
    time.sleep(0.3)
    return ended and ended["params"]["turn"]["status"]


def about(client, since):
    """What a client heard of this conversation."""
    return [n for n in client.notes[since:] if (n.get("params") or {}).get("threadId") == th]


def begun(client, since):
    """The turns a client heard begin."""
    return [params["turn"]["id"] for params in s.named(client, since, "turn/started")]


def names(client, since):
    """The user messages a client heard of, by the name their sender gave them."""
    return [i["clientId"] for i in s.items(client, since, "userMessage")]


s.step("b starts a turn; a did nothing")
s.model.reply(message("for b", "m1"))
at, bt = a.mark(), b.mark()
turn = b.result("turn/start", start("from b", "b-1"))["turn"]["id"]
s.same("a client hears the end of a turn that another one began", over(a, at), "completed")
s.check("a client hears the whole turn of another one, word for word what that one hears", about(a, at) == about(b, bt))
s.same("turn/started tells everybody the id that turn/start was answered with", begun(a, at), [turn])
s.same("a message carries the name that its sender gave it", names(a, at), ["b-1"])
s.model.reply(message("for b again", "m2"))
at = a.mark()
b.result("turn/start", start("from b, without a name"))
over(a, at)
s.same("a message that was given no name carries none", names(a, at), [None])

s.step("a sends turn/start while the turn of b runs")
s.model.reply(slow("m3"))
s.model.reply(message("for both", "m4"))
at, bt = a.mark(), b.mark()
turn = b.result("turn/start", start("from b", "b-2"))["turn"]["id"]
a.until("item/agentMessage/delta", at)
s.same("turn/start while another client's turn runs is answered with that turn",
       a.result("turn/start", start("from a", "a-2"))["turn"]["id"], turn)
s.same("that turn has both messages, each with its own name, at both clients",
       [over(a, at), begun(a, at), names(a, at), names(b, bt)], ["completed", [turn], ["b-2", "a-2"], ["b-2", "a-2"]])
s.model.clear()

s.step("a steers the turn of b, with the id it heard")
s.model.reply(slow("m5"))
s.model.reply(message("steered", "m6"))
at = a.mark()
b.result("turn/start", start("from b", "b-3"))
heard = a.until("turn/started", at)["params"]["turn"]["id"]
a.until("item/agentMessage/delta", at)
s.same("a client can steer the turn of another, by the id it heard",
       a.ask("turn/steer", {**start("from a", "a-3"), "expectedTurnId": heard}).get("result"),
       {"turnId": heard})
s.same("a message steered into another client's turn is in it",
       [over(a, at), names(a, at)], ["completed", ["b-3", "a-3"]])
s.model.clear()

s.step("a stops the turn of b, with the id it heard")
s.model.reply(slow("m7"))
at, bt = a.mark(), b.mark()
b.result("turn/start", start("from b", "b-4"))
heard = a.until("turn/started", at)["params"]["turn"]["id"]
a.until("item/agentMessage/delta", at)
s.same("a client can stop the turn of another, by the id it heard",
       a.ask("turn/interrupt", {"threadId": th, "turnId": heard}).get("result"), {})
s.same("both clients hear that the turn was interrupted", [over(a, at), over(b, bt)], ["interrupted", "interrupted"])
s.model.clear()

s.step("a question: both are asked, the first answer counts")
ways = {"approvalPolicy": "untrusted", "sandboxPolicy": {"type": "workspaceWrite", "networkAccess": False}}
s.model.reply(call("k1", "exec_command", {"cmd": "echo yes > card.txt"}))
s.model.reply(message("written", "m8"))
at, bt = a.mark(), b.mark()
b.result("turn/start", start("from b, asking first", "b-5", **ways))
mine, theirs = a.question(), b.question()
s.check("a question comes to both clients, with the same id and the same words", mine and mine == theirs)
a.answer(mine, {"decision": "accept"})
s.same("the turn goes on by the first answer", over(b, bt), "completed")
s.same("the other client hears that the question was answered", s.named(b, bt, "serverRequest/resolved"),
       [{"threadId": th, "requestId": mine["id"]}])
told = [params["threadSettings"] for params in s.named(a, at, "thread/settings/updated")]
s.same("a client hears of the settings another one gave with its message, and whether the conversation plans",
       [[each["approvalPolicy"], each["collaborationMode"]["mode"]] for each in told], [["untrusted", "default"]])

s.step("both send turn/start in one breath")
s.model.reply(slow("m9"))
s.model.reply(message("for both", "m10"))
at = a.mark()
for client, words, mine in ((a, "from a", "a-6"), (b, "from b", "b-6")):
    client.count += 1
    client.send({"id": client.count, "method": "turn/start", "params": start(words, mine)})
time.sleep(0.1)
over(a, at)
answers = [client.answers.pop(client.count)["result"]["turn"]["id"] for client in (a, b)]
s.same("two clients' turn/start in one breath are answered with the one turn there is", answers, begun(a, at) * 2)
s.same("the messages of two clients in one breath are both in that one turn", sorted(names(a, at)), ["a-6", "b-6"])
s.model.clear()

s.step("b leaves in the middle of its turn")
s.model.reply(slow("m11"))
at = a.mark()
b.result("turn/start", start("from b", "b-7"))
a.until("item/agentMessage/delta", at)
b.end()
s.same("a turn goes on to its end without the client that began it", over(a, at), "completed")
s.end()
