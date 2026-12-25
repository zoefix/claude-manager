"""Commands that go on once their turn is over, output piece by piece, a look at what they print, a web search, the
tokens used, and compaction.

Relied on by crates/cm-chat/src/codex/running/mod.rs, crates/cm-chat/src/codex/rows/command.rs,
crates/cm-chat/src/codex/usage/tokens.rs, crates/cm-chat/src/codex/conversation/rows.rs
"""
from bed.events import call, message, usage, web_search
from bed.scene import Scene

s = Scene("running", model="gpt-5.5", top="model_auto_compact_token_limit = 60000")
a = s.app()
th = s.thread(a)

s.step("a command that prints as it goes")
COUNT = "for i in 1 2 3; do echo line $i; sleep 0.3; done"
s.model.reply(call("c1", "exec_command", {"cmd": COUNT, "yield_time_ms": 5000}))
s.model.reply(message("done", "m1"), used=usage(1200, 40, cached=800, reasoning=16))
since, _ = s.say(a, th, "count")
item = s.items(a, since, "commandExecution")[0]
s.same("a command's item has its words behind the shell's, all of the output and how it ended",
       [item[key] for key in ("command", "status", "exitCode", "aggregatedOutput")],
       [f"/bin/bash -lc '{COUNT}'", "completed", 0, "line 1\nline 2\nline 3\n"])
pieces = "".join(p["delta"] for p in s.named(a, since, "item/commandExecution/outputDelta"))
s.check("the pieces of an output are the end of it: what came at once is not among them",
        bool(pieces) and item["aggregatedOutput"].endswith(pieces))
tokens = [p["tokenUsage"] for p in s.named(a, since, "thread/tokenUsage/updated")]
s.same("the tokens of the last answer are told, those from the cache among those that went in", tokens[-1]["last"], {
    "totalTokens": 1240, "inputTokens": 1200, "cachedInputTokens": 800, "cacheWriteInputTokens": 0,
    "outputTokens": 40, "reasoningOutputTokens": 16})
s.same("the tokens of the whole conversation are told", tokens[-1]["total"]["totalTokens"],
       tokens[0]["total"]["totalTokens"] + 1240)
s.check("how much the model can hold is told with the tokens", tokens[-1]["modelContextWindow"] > 100_000)

s.step("a command that goes on in the background; the turn ends before it does")
SERVE = "echo ready; sleep 2; echo late; sleep 60"
s.model.reply(call("c2", "exec_command", {"cmd": SERVE, "yield_time_ms": 400}))
s.model.reply(message("It keeps running", "m2"))
since, turn = s.say(a, th, "start a server")
begun = s.items(a, since, "commandExecution", "item/started")[0]
s.same("a turn does not wait for a command in the background, and nothing tells of an end of that",
       [turn["status"], s.items(a, since, "commandExecution")], ["completed", []])
running = a.result("thread/backgroundTerminals/list", {"threadId": th})["data"]
s.same("thread/backgroundTerminals/list has such a command, by the ids of its item and as the model wrote it",
       [[one[key] for key in ("itemId", "processId", "command")] for one in running],
       [[begun["id"], begun["processId"], SERVE]])
late = a.until("item/commandExecution/outputDelta", since, where=lambda p: "late" in p["delta"])
s.same("what a command in the background prints comes all the while, under the turn that began it",
       late and [late["params"]["itemId"], late["params"]["turnId"]], ["c2", turn["id"]])

s.step("the model looks at it again and types into it")
s.model.reply(call("c3", "write_stdin", {"session_id": int(begun["processId"]), "chars": "", "yield_time_ms": 300}))
s.model.reply(message("still there", "m3"))
since, _ = s.say(a, th, "how is it")
looks = s.named(a, since, "item/commandExecution/terminalInteraction")
s.same("a look at a command is no item of its own, only a word of that command",
       [s.items(a, since, "commandExecution"), [(look["itemId"], look["stdin"]) for look in looks]], [[], [("c2", "")]])

s.step("stopping it")
since = a.mark()
ending = a.ask("thread/backgroundTerminals/terminate", {"threadId": th, "processId": running[0]["processId"]})
s.same("thread/backgroundTerminals/terminate ends a command in the background",
       ending.get("result"), {"terminated": True})
over = a.until("item/completed", since)["params"]
s.same("the item of a terminated command comes then, under the turn that began it, with all it printed",
       [over["turnId"], over["item"]["id"], over["item"]["status"], over["item"]["aggregatedOutput"]],
       [turn["id"], "c2", "failed", "ready\nlate\n"])
s.check("the exit code of a terminated command is one the app takes for a stop",
        over["item"]["exitCode"] in (-1, 137, 143))
s.same("a terminated command is no longer listed",
       a.result("thread/backgroundTerminals/list", {"threadId": th})["data"], [])

s.step("a web search")
s.model.reply(web_search("ws1", "codex app-server"), message("found it", "m4"))
since, _ = s.say(a, th, "search")
s.same("the item of a web search has what it looked for", [
    [item["query"], item["action"]["type"], item["action"]["query"]] for item in s.items(a, since, "webSearch")],
    [["codex app-server", "search", "codex app-server"]])

s.step("compaction asked for by the user")
s.model.reply(message("Summary: we counted.", "m5"))
since = a.mark()
a.result("thread/compact/start", {"threadId": th})
ended = a.until("turn/completed", since)
s.same("a compaction the user asks for is a turn of its own", ended["params"]["turn"]["status"], "completed")
for method in ("item/started", "item/completed"):
    s.same(f"{method} tells of a compaction as one item", [item["type"] for item in s.items(a, since, method=method)],
           ["contextCompaction"])

s.step("compaction by itself, when a turn has used too much")
s.model.reply(call("c4", "exec_command", {"cmd": "echo big"}), used=usage(70000, 100))
s.model.reply(message("Summary: it was big.", "m6"))
s.model.reply(message("and on we go", "m7"))
since, _ = s.say(a, th, "something big")
s.same("a compaction in the middle of a turn is an item among the others", [item["type"] for item in s.items(a, since)],
       ["userMessage", "commandExecution", "contextCompaction", "agentMessage"])
at = next(at for at, note in enumerate(a.notes) if at >= since and note["method"] == "item/completed"
          and note["params"]["item"]["type"] == "contextCompaction")
told = [note["params"]["tokenUsage"]["last"]["totalTokens"] for note in a.notes[since:at]
        if note["method"] == "thread/tokenUsage/updated"]
s.check("how full the context is comes anew before a compaction is over", told[0] == 70100 and 0 < told[-1] < 60000)

s.step("read again later")
page = a.result("thread/turns/list", {"threadId": th, "limit": 20, "itemsView": "full"})["data"]
s.same("the history has the same items, a command that outlived its turn at the end of it",
       [[item["type"] for item in turn["items"]] for turn in reversed(page)],
       [["userMessage", "commandExecution", "agentMessage"], ["userMessage", "agentMessage", "commandExecution"],
        ["userMessage", "agentMessage"], ["userMessage", "webSearch", "agentMessage"], ["contextCompaction"],
        ["userMessage", "commandExecution", "contextCompaction", "agentMessage"]])
s.end()
