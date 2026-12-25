"""What goes wrong with the model: used-up limits, refusals, a line that breaks, another model than asked for.

Relied on by crates/cm-chat/src/codex/ending.rs, crates/cm-chat/src/codex/conversation/retry.rs,
crates/cm-daemon/src/crew/engine/ends.rs, crates/cm-daemon/src/codex/reading/limits.rs
"""
import json
import time

from bed.events import message
from bed.model import Refusal, Reply
from bed.scene import Scene

MADE_UP = "made up by the test bed"
SOON = int(time.time()) + 3600
LIMITS = {
    "x-codex-primary-used-percent": "100.0", "x-codex-primary-window-minutes": "300",
    "x-codex-primary-reset-at": str(SOON), "x-codex-secondary-used-percent": "41.0",
    "x-codex-secondary-window-minutes": "10080", "x-codex-secondary-reset-at": str(SOON + 86400),
}
s = Scene("errors", model="gpt-5.5", stream_retries=2, request_retries=1)
a = s.app()
unlike = []


def turn_of(*answers, wait=True, **params):
    """A conversation with one turn, whose requests get the next answer each, the last one again and again."""
    th = s.thread(a, **params)
    for answer in [*answers, *[answers[-1]] * 12]:
        s.model.reply(answer)
    since, turn = s.say(a, th, "go", wait=wait)
    if wait:
        s.model.clear()
    return th, since, turn


def told(th, since):
    """The notices of one conversation."""
    return [n for n in a.notes[since:] if n["params"].get("threadId") == th]


def fail(*answers):
    """The error a turn ends with, which the last `error` before it has too, the only one with no try after it."""
    th, since, turn = turn_of(*answers)
    errors = [n["params"] for n in told(th, since) if n["method"] == "error"]
    if [e["willRetry"] for e in errors] != [True] * (len(errors) - 1) + [False] or errors[-1]["error"] != turn["error"]:
        unlike.append(turn["error"])
    return turn["error"]


def refuse(status, **error):
    return Refusal(status, {"error": {"message": MADE_UP, **error}})


def failed(code, words):
    return Reply([], end="failed", error=(code, words))


def kind(error):
    """What the app tells errors apart by: the HTTP status where one is told, else the name."""
    info = error["codexErrorInfo"]
    if isinstance(info, str):
        return info
    [(name, more)] = info.items()
    return more.get("httpStatusCode") or name


def words(error):
    """What the service said, also where the error has its raw answer."""
    try:
        return json.loads(error["message"])["error"]["message"]
    except ValueError:
        return error["message"]


def is_own_window(error):
    """Whether the words mean the plan's own window, which is over by itself."""
    return error["message"].replace("’", "'").startswith("You've hit your usage limit")


def windows(since):
    """The account's limits as last told: how full, how long, when they begin anew."""
    limits = s.named(a, since, "account/rateLimits/updated")[-1]["rateLimits"]
    shares = [limits[place] for place in ("primary", "secondary")]
    return limits["limitId"], [(round(w["usedPercent"]), w["windowDurationMins"], w["resetsAt"]) for w in shares]


s.step("limits")
USED_UP = {"type": "usage_limit_reached", "message": "The usage limit has been reached", "plan_type": "plus",
           "resets_at": SOON}
th, since, turn = turn_of(Refusal(429, {"error": USED_UP}, LIMITS))
s.same("a used-up limit has a name of its own", kind(turn["error"]), "usageLimitExceeded")
s.check("the words say when it is the plan's own window", is_own_window(turn["error"]))
s.same("how full the windows are is told, and when they begin anew", windows(since),
       ("codex", [(100, 300, SOON), (41, 10080, SOON + 86400)]))
order = [n["method"] for n in a.notes[since:]]
s.check("that comes before the turn's end", order.index("account/rateLimits/updated") < order.index("turn/completed"))
s.same("the conversation's status tells the end too",
       [p["status"]["type"] for p in s.named(a, since, "thread/status/changed") if p["threadId"] == th],
       ["active", "systemError"])
for title, answer in (("a plan without Codex", refuse(429, type="usage_not_included")),
                      ("no money left", refuse(429, type="insufficient_quota", code="insufficient_quota"))):
    error = fail(answer)
    s.same(f"{title}: the same name, but not the words for that window",
           (kind(error), is_own_window(error)), ("usageLimitExceeded", False))
s.same("too many requests: told by the status", kind(fail(refuse(429, code="rate_limit_exceeded"))), 429)
s.same("the model is busy", kind(fail(refuse(503, code="server_is_overloaded"))), "serverOverloaded")

s.step("refusals")
s.same("a bad request: the service's words come through",
       words(fail(refuse(400, type="invalid_request_error"))), MADE_UP)
s.same("signed out: told by the status", kind(fail(refuse(401, code="invalid_api_key"))), 401)
s.same("no such model: the service's words come through", words(fail(refuse(404, code="model_not_found"))), MADE_UP)
s.same("trouble at the service", kind(fail(refuse(500))), "internalServerError")
s.same("too long for the model",
       kind(fail(failed("context_length_exceeded", "Your input exceeds the context window"))), "contextWindowExceeded")
s.same("refused by policy", kind(fail(failed("cyber_policy", "This request was blocked"))), "cyberPolicy")
s.same("a bad prompt: the service's words come through",
       words(fail(failed("invalid_prompt", "Invalid prompt"))), "Invalid prompt")
s.check("an answer cut short by its length ends the turn with an error too",
        words(fail(Reply(message("half an ans", "m1"), end="incomplete", error=("max_output_tokens", "")))))

s.step("the line breaks")
half = Reply(message("I was about to say", "m2"), end="cut")
th, since, turn = turn_of(half, Reply(message("I was about to say it all", "m3")))
course = [("tries again", n["params"]["willRetry"]) if n["method"] == "error" else n["params"]["item"]["text"]
          for n in told(th, since)
          if n["method"] == "error"
          or n["method"] == "item/completed" and n["params"]["item"]["type"] == "agentMessage"]
s.same("what was said till then is a message of its own, then it says that it tries again", course,
       ["I was about to say", ("tries again", True), "I was about to say it all"])
page = a.result("thread/turns/list", {"threadId": th, "limit": 1, "itemsView": "full"})["data"]
s.same("the history has both messages, and no error",
       [(t["error"], [i.get("text") for i in t["items"][1:]]) for t in page],
       [(None, ["I was about to say", "I was about to say it all"])])
# For the sample.
s.model.reply(message("yes", "m3b"))
s.say(a, th, "and now")
s.model.clear()
s.check("again and again: the turn fails in words that the app knows",
        words(fail(half)).startswith("stream disconnected before completion"))
s.same("every failed turn ended with its last error, and only that one said that nothing is tried again", unlike, [])
th, since, turn = turn_of(half, wait=False, config={"model_providers.mock.base_url": "http://127.0.0.1:9/v1"})
first = a.until("error", since, where=lambda p: p["threadId"] == th)
a.until("error", a.notes.index(first) + 1, where=lambda p: p["threadId"] == th)
s.model.clear()
heard = told(th, since)
s.same("while nobody can be reached it tries again and again, and the turn goes on",
       ([n["params"]["willRetry"] for n in heard if n["method"] == "error"],
        "turn/completed" in [n["method"] for n in heard]), ([True, True], False))

s.step("another model answers than the one asked for")
th, since, turn = turn_of(Reply(message("hello", "m4"), headers={"openai-model": "gpt-5.2"}))
heard = [n["method"] for n in told(th, since)]
s.same("that is told while the turn runs",
       [(p["turnId"], p["toModel"]) for p in s.named(a, since, "model/rerouted")], [(turn["id"], "gpt-5.2")])
s.check("before its end", heard.index("model/rerouted") < heard.index("turn/completed"))

s.step("limits on a turn that works")
th = s.thread(a)
s.model.reply(Reply(message("fine", "m5"), headers={**LIMITS, "x-codex-primary-used-percent": "63.5"}))
since, turn = s.say(a, th, "go")
s.same("they are told then too", windows(since), ("codex", [(64, 300, SOON), (41, 10080, SOON + 86400)]))

s.step("after an error the same conversation goes on")
s.model.reply(refuse(400))
s.say(a, th, "this one fails")
s.model.clear()
s.model.reply(message("I am back", "m6"))
since, turn = s.say(a, th, "again")
s.same("the next turn goes as ever", turn["status"], "completed")
turns = a.result("thread/turns/list", {"threadId": th, "limit": 9, "itemsView": "full"})["data"]
s.same("the history keeps what went wrong", [(t["status"], t["error"] and words(t["error"])) for t in turns],
       [("completed", None), ("failed", MADE_UP), ("completed", None)])

# For the sample: `compact_review` looks at this.
s.model.reply(message(" ".join(["summary"] * 80), "m7"))
since = a.mark()
a.ask("thread/compact/start", {"threadId": th})
begun = a.until("turn/started", since)["params"]["turn"]["id"]
a.ask("turn/steer", {"threadId": th, "expectedTurnId": begun, "input": [{"type": "text", "text": "hey"}]})
a.until("turn/completed", since)
s.end()
