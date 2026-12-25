"""What belongs to one conversation, its environment variables and its instructions: which of them have to be given
again on resume and fork, and that they go before config.toml.

Relied on by crates/cm-daemon/src/chat/codex/settings.rs, crates/cm-chat/src/codex/conversation/link.rs
"""
from bed.events import call, message
from bed.scene import Scene

s = Scene("thread_env", model="gpt-5.5")
SET = {"shell_environment_policy.set": {"CM_TEST": "1"}}
WORDS = "ALWAYS-SAY-PLEASE"
OTHER = "NEVER-SAY-PLEASE"
SEE = "echo CM=$CM_TEST ANOTHER=$ANOTHER PATH=${PATH:+set} HOME=$HOME THREAD=$CODEX_THREAD_ID"


def look(client, thread):
    """What a command of the conversation has as CM_TEST, and which instructions the model gets, each time it does."""
    s.model.reply(call("c", "exec_command", {"cmd": SEE}))
    s.model.reply(message("ok", "m"))
    since, _ = s.say(client, thread, "look")
    s.model.clear()
    printed = s.items(client, since, "commandExecution")[-1]["aggregatedOutput"]
    seen = dict(pair.split("=", 1) for pair in printed.split())
    around.append([seen["PATH"], seen["HOME"]])
    told = [p["text"] for i in s.asked()["input"] if i.get("role") == "developer" for p in i["content"]]
    return [seen["CM"], seen["ANOTHER"], [words for text in told for words in (WORDS, OTHER) if words in text]]


around = []
a = s.app("a")
s.step("thread/start")
with_both = s.thread(a, config=SET, developerInstructions=WORDS)
s.same("variables and instructions given with thread/start count", look(a, with_both), ["1", "", [WORDS]])
without = s.thread(a)
s.same("variables and instructions count for their conversation, not for another in the same program",
       look(a, without), ["", "", []])
a.result("thread/resume", {
    "threadId": without, "excludeTurns": True, "config": SET, "developerInstructions": WORDS})
s.same("variables and instructions from whoever has the conversation open already change nothing with thread/resume",
       look(a, without), ["", "", []])

s.step("thread/fork in the same program")
branch = a.result("thread/fork", {"threadId": with_both})["thread"]["id"]
s.same("a copy has the instructions, and none of the variables", look(a, branch), ["", "", [WORDS]])
branch = a.result("thread/fork", {
    "threadId": with_both, "config": SET, "developerInstructions": OTHER})["thread"]["id"]
s.same("a copy has the variables it is given; other instructions do not count yet", look(a, branch), ["1", "", [WORDS]])
a.end()

s.step("a new program: thread/resume")
b = s.app("b")
b.result("thread/resume", {"threadId": with_both, "excludeTurns": True})
s.same("a new server still has the instructions of a conversation, and has forgotten its variables",
       look(b, with_both), ["", "", [WORDS]])
b.end()
c = s.app("c")
c.result("thread/resume", {
    "threadId": with_both, "excludeTurns": True, "config": SET, "developerInstructions": WORDS})
s.same("given again with thread/resume the variables count, and the instructions are not told twice",
       look(c, with_both), ["1", "", [WORDS]])
c.end()
d = s.app("d")
d.result("thread/resume", {
    "threadId": with_both, "excludeTurns": True, "config": SET, "developerInstructions": OTHER})
s.same("other instructions given with thread/resume do not count yet", look(d, with_both), ["1", "", [WORDS]])
s.model.reply(message("Summary: we looked.", "sum"))
since = d.mark()
d.ask("thread/compact/start", {"threadId": with_both})
d.until("turn/completed", since)
s.same("after a compaction the other instructions count, in place of the first ones",
       look(d, with_both), ["1", "", [OTHER]])
d.end()

s.step("the same through config.toml")
s.configure(more='[shell_environment_policy]\nset = { CM_TEST = "from-config-toml" }\n')
e = s.app("e")
s.same("variables from config.toml count for every conversation", look(e, s.thread(e)), ["from-config-toml", "", []])
s.same("the variables of a conversation go before those from config.toml",
       look(e, s.thread(e, config=SET)), ["1", "", []])
s.same("the variables of a conversation go before those from config.toml one by one, by name",
       look(e, s.thread(e, config={"shell_environment_policy.set": {"ANOTHER": "1"}})),
       ["from-config-toml", "1", []])
s.check("in all of these the rest of the environment is as it was",
        all(each == ["set", "/home/lab"] for each in around))
s.end()
