"""The speed of a conversation: the tier a turn names stays until `null` or `default`, also for who takes the
conversation up later; a copy starts without one.

Relied on by crates/cm-chat/src/codex/controls/speed.rs, crates/cm-chat/src/codex/controls/mod.rs
"""
from bed.events import message
from bed.scene import CODEX_HOME, Scene

s = Scene("tiers", model="gpt-5.5")
OPEN = {"cwd": "/home/lab/work", "approvalPolicy": "never", "approvalsReviewer": "user",
        "sandbox": "danger-full-access"}
PLAIN = (None, [])
BACK = (None, ["default"])


def turn(client, thread, **params):
    """The tier one turn asked the model for, and what the client was told the settings are."""
    s.model.reply(message("ok", "m"))
    since, _ = s.say(client, thread, "go", **params)
    told = [each["threadSettings"].get("serviceTier") for each in s.named(client, since, "thread/settings/updated")]
    return s.model.asked[-1].get("service_tier"), told


a = s.app()
rows = {row["id"]: row for row in a.result("model/list", {"limit": 50})["data"]}
s.same("a model says which tiers it has", [tier["id"] for tier in rows["gpt-5.5"]["serviceTiers"]], ["priority"])
s.same("and which it has by itself", (rows["gpt-5.5"]["defaultServiceTier"], rows["gpt-6-sol"]["defaultServiceTier"]),
       (None, "priority"))

s.step("a conversation at the standard speed")
opened = a.result("thread/start", OPEN)
th = opened["thread"]["id"]
s.same("it opens without a tier", opened["serviceTier"], None)
s.same("a turn asks for none", turn(a, th), PLAIN)
s.same("a tier goes with the turn that names it, and is told", turn(a, th, serviceTier="priority"),
       ("priority", ["priority"]))
s.same("it stays", turn(a, th), ("priority", []))
s.same("null takes it back, which is told as default", turn(a, th, serviceTier=None), BACK)
turn(a, th, serviceTier="priority")
s.same("so does default", turn(a, th, serviceTier="default"), BACK)
s.same("for good", turn(a, th), PLAIN)
s.same("one the model does not list is told, and not asked for", turn(a, th, serviceTier="ultrafast"),
       (None, ["ultrafast"]))
s.same("nor later", turn(a, th), PLAIN)

s.step("another model")
s.same("one that has the tier is asked with it",
       turn(a, th, model="gpt-5.6-luna", serviceTier="priority")[0], "priority")
s.same("one that is in no list is not", turn(a, th, model="no-such-model")[0], None)

s.step("opened again")
turn(a, th, model="gpt-5.5", serviceTier="priority")
a.end()
b = s.app("b")
s.same("the answer says the tier", b.result("thread/resume", {"threadId": th, "excludeTurns": True})["serviceTier"],
       "priority")
s.same("which goes on", turn(b, th), ("priority", []))
s.same("a copy opens without", b.result("thread/fork", {"threadId": th})["serviceTier"], None)
b.end()

config = f"{CODEX_HOME}/config.toml"
with open(config, encoding="utf-8") as file:
    before = file.read()
for word in ("priority", "fast"):
    s.step(f"the person's own setting: {word}")
    with open(config, "w", encoding="utf-8") as file:
        file.write(f'service_tier = "{word}"\n' + before)
    c = s.app(f"c-{word}")
    own = c.result("thread/start", OPEN)
    s.same("it opens with the tier", own["serviceTier"], "priority")
    mine = own["thread"]["id"]
    s.same("and asks for it", turn(c, mine), ("priority", []))
    s.same("null takes it back", turn(c, mine, serviceTier=None), BACK)
    s.same("for good", turn(c, mine), PLAIN)
    s.same("default changes nothing then", (turn(c, mine, serviceTier="default"), turn(c, mine)), (PLAIN, PLAIN))
    c.end()
with open(config, "w", encoding="utf-8") as file:
    file.write(before)

s.step("a model that has one by itself")
d = s.app("d")
own = d.result("thread/start", {**OPEN, "model": "gpt-6-sol"})
s.same("the server leaves that to its clients: it opens without", own["serviceTier"], None)
mine = own["thread"]["id"]
ways = ({}, {"serviceTier": "default"}, {}, {"serviceTier": None}, {"model": "gpt-5.5"}, {"model": "gpt-6-sol"})
s.same("and asks for none, whatever is said but the tier",
       [turn(d, mine, **way)[0] for way in ways], [None] * len(ways))
s.end()
