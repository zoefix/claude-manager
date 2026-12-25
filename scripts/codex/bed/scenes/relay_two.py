"""Through our relay: two conversations at once, each with a relay of its own; the account's own relay beside them.

Relied on by apps/desktop/guest/codex/relay.py, crates/cm-daemon/src/codex/threads.rs,
crates/cm-daemon/src/codex/keeper.rs
"""
import json

from bed.events import message
from bed.scene import HOME, Scene
from bed.relay import project, relay

s = Scene("relay_two", model="gpt-5.5")
s.server()
one, two = project("one"), project("two")
a, b = relay(s, "a", one), relay(s, "b", two)
account = relay(s, "account", HOME, role="account")

s.step("both speak at the same time")
threads = [s.thread(client, cwd=folder) for client, folder in ((a, one), (b, two))]
words = [" ".join(f"{letter}{i}" for i in range(150)) for letter in "pq"]
# The model answers whoever asks first: which of the two that is does not matter, only that no word strays.
for index, text in enumerate(words):
    s.model.reply(message(text, f"m{index}", pause=0.01))
marks = [s.say(client, thread, "go", wait=False) for client, thread in zip((a, b), threads)]
texts = []
for client, thread, (since, turn) in zip((a, b), threads, marks):
    ended = client.until("turn/completed", since)
    s.same(f"{client.name}'s turn ends well", [ended["params"]["turn"][key] for key in ("id", "status")],
           [turn, "completed"])
    told = {note["params"].get("threadId") for note in client.notes if note["method"].startswith(("turn/", "item/"))}
    s.same(f"{client.name} hears only of its own turns", told, {thread})
    deltas = "".join(p["delta"] for p in s.named(client, since, "item/agentMessage/delta"))
    texts.append(deltas)
    s.check(f"{client.name}'s pieces add up to its answer", deltas == s.items(client, since, "agentMessage")[0]["text"])
s.check("each got one of the two answers whole", sorted(texts) == sorted(words))

s.step("what the account's own relay hears meanwhile")
for thread in threads:
    account.until("thread/status/changed", 0, where=lambda params: params["threadId"] == thread)
told = [(note["method"], note["params"].get("threadId") or note["params"].get("thread", {}).get("id"))
        for note in account.notes]
s.check("the account's relay hears that each conversation began, and how it stands", all(
    (method, thread) in told for method in ("thread/started", "thread/status/changed") for thread in threads))
s.check("the account's relay hears nothing of any turn",
        not any(method.startswith(("turn/", "item/")) for method, _ in told))
s.check("the account's relay can ask about the account",
        "account" in account.result("account/read", {"refreshToken": False}))
s.check("none of what the relays say themselves holds words",
        all("p1" not in json.dumps(client.own) for client in (a, b, account)))

s.step("one of them ends; the other does not notice")
s.same("a relay ends by itself, quietly, while another goes on", a.end(), (0, ""))
s.model.reply(message("still here", "m9"))
_, done = s.say(b, threads[1], "and you?")
s.same("a conversation goes on when the relay of another ends", done["status"], "completed")
s.end()
