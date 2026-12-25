"""What a scene recorded, cut to what the Rust tests play again.

A recording has a line for each thing said, in both directions and in its order, with the time and
the connection. Two crates have samples of their own, and `keep` writes those that are there
already: for one more, put an empty file in its place first.

`crates/cm-chat/tests/fixtures/codex/samples/<scene>.jsonl` has every request, answer and
notification of the server's, made small in three ways, which `tests/codex_support/sample.rs` undoes:
  - fields that no reader of a conversation looks at are gone (GONE and the like);
  - fields that say the usual, null mostly, are left out: `defaults.json` says what the usual is;
  - an id told more than once stands in the first line, and `#7` is the seventh of them.

`crates/cm-daemon/src/chat/codex/tests/samples/<relay>.jsonl` has all that one relay heard and said,
its own words too, with a few pieces of a long output instead of all."""

import collections
import json
from pathlib import Path
import re

REPO = Path(__file__).resolve().parent.parent.parent
ENGINE = REPO / "crates/cm-chat/tests/fixtures/codex"
DAEMON = REPO / "crates/cm-daemon/src/chat/codex/tests/samples"
# The daemon's samples are cut from these; other scenes have relays of the same names.
RELAYED = ("relay_away", "relay_engine", "relay_first", "relay_left")

# It names the computer.
UNTOLD_NOTES = {"remoteControl/status/changed"}
# Long, and about no conversation.
UNTOLD_ANSWERS = {"config/read", "model/list"}
GONE = {
    "emittedAtMs", "daybreakEnabled", "daybreakProgramPropagationEnrolled", "text_elements",
    "attachedToThreadId", "sectionEnteredAt", "section", "projectId", "extra", "itemsRevision",
    "backwardsCursor", "turnsBackwardsCursor", "itemsBackwardsCursor", "toolListMeta",
    "toolsError", "httpOrigin", "httpUrl", "icons", "websiteUrl", "osPid", "cpuPercent",
    "rssKb", "sourceKey", "misalignment", "inputSchema", "resources", "resourceTemplates",
    "readState", "readStates",
}
GONE_FROM_THREAD = {
    "path", "sessionId", "environments", "recencyAt", "cliVersion", "originator", "historyMode",
    "modelProvider", "ephemeral", "createdAt", "updatedAt", "gitInfo",
}
# From what stands beside the thread in an answer, and from `threadSettings`.
GONE_FROM_SETTINGS = {
    "modelProvider", "disabledPluginIds", "runtimeWorkspaceRoots", "instructionSources",
    "multiAgentMode", "environments", "personality", "activePermissionProfile",
}
GONE_FROM_INITIALIZE = {"userAgent", "codexHome", "platformFamily", "platformOs", "clientInfo"}

ITEM = {"startedAtMs": None, "completedAtMs": None}
TOKENS = {"cachedInputTokens": 0, "cacheWriteInputTokens": 0, "reasoningOutputTokens": 0}
# The usual, by the key an object stands under or by its `type`.
BY_KEY = {
    "turn": {
        "clientTurnId": None, "items": [], "itemsView": "notLoaded", "status": "inProgress",
        "error": None, "startedAt": None, "completedAt": None, "durationMs": None,
    },
    "thread": {
        "forkedFromId": None, "parentThreadId": None, "preview": "", "name": None,
        "reasoningEffort": None, "status": {"type": "idle"}, "threadSource": None,
        "agentNickname": None, "agentRole": None, "turns": [],
    },
    "rateLimits": {
        "limitId": "codex", "limitName": None, "normalModelSlug": None, "primary": None,
        "secondary": None, "credits": None, "individualLimit": None, "spendControlReached": None,
        "planType": None, "rateLimitReachedType": None,
    },
    "run": {
        "eventName": "preToolUse", "handlerType": "command", "executionMode": "sync",
        "scope": "turn", "displayOrder": 0, "completedAt": None, "durationMs": None,
        "entries": [],
    },
    "total": TOKENS,
    "last": TOKENS,
}
BY_TYPE = {
    "active": {"activeFlags": []},
    "userMessage": {**ITEM, "clientId": None},
    "agentMessage": {
        **ITEM, "moderation": None, "phase": None, "memoryCitation": None, "delivery": None,
        "questions": None, "fileEnvironment": None,
    },
    "commandExecution": {
        **ITEM, "pluginId": None, "scriptPath": None, "processId": None, "source": "unifiedExecStartup",
        "aggregatedOutput": None, "exitCode": None, "durationMs": None,
    },
    "mcpToolCall": {
        **ITEM, "environmentId": None, "appContext": None, "mcpAppUi": None, "pluginId": None,
        "readOnlyHint": None, "result": None, "error": None, "durationMs": None,
    },
    "fileChange": ITEM,
    "subAgentActivity": {**ITEM, "model": None, "reasoningEffort": None},
    "collabAgentToolCall": {**ITEM, "prompt": None, "model": None, "reasoningEffort": None},
    "reasoning": ITEM,
    "contextCompaction": ITEM,
    "enteredReviewMode": ITEM,
    "exitedReviewMode": ITEM,
    "webSearch": ITEM,
    "plan": ITEM,
}
ID = re.compile(r"[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}")
# Pieces of one item's output that a relay's sample keeps.
PIECES = 3


def dense(value):
    return json.dumps(value, ensure_ascii=False, separators=(",", ":"))


# ---- for cm-chat ----


def usual_of(key, value):
    if "itemsView" in value and "id" in value:
        key = "turn"
    kind = value.get("type")
    return BY_KEY.get(key) or (BY_TYPE.get(kind) if isinstance(kind, str) else None) or {}


def _gone_from(value):
    gone = set(GONE)
    if "historyMode" in value and "preview" in value:
        gone |= GONE_FROM_THREAD
        gone |= {"source"} if value.get("source") == "vscode" else set()
        gone |= {"canAcceptDirectInput"} if value.get("canAcceptDirectInput") is not False else set()
    elif "approvalsReviewer" in value and ("instructionSources" in value or "disabledPluginIds" in value):
        gone |= GONE_FROM_SETTINGS
        gone |= {"serviceTier"} if value.get("serviceTier") is None else set()
    if "itemsView" in value and value.get("rootTurnId") in (None, value.get("id")):
        gone.add("rootTurnId")
    if "platformOs" in value or "clientInfo" in value:
        gone |= GONE_FROM_INITIALIZE
    return gone


def slim(value, key=None):
    """`value` without what no reader looks at."""
    if isinstance(value, list):
        return [slim(entry) for entry in value]
    if isinstance(value, str):
        is_told = key in ("developer_instructions", "instructions")
        text = value[:60] + "…" if is_told and len(value) > 80 else value
        return text.replace("/bed/bed/", "/home/lab/bed/")
    if not isinstance(value, dict):
        return value
    gone = _gone_from(value)
    kept = {name: slim(entry, name) for name, entry in value.items() if name not in gone}
    item = kept.get("item")
    if isinstance(item, dict):
        # The item says the same itself.
        for name in ("startedAtMs", "completedAtMs"):
            if name in kept and kept[name] == item.get(name):
                del kept[name]
        if kept.get("contentTokenCount", 0) is None:
            del kept["contentTokenCount"]
    return kept


def without_usual(value, key=""):
    if isinstance(value, list):
        return [without_usual(entry) for entry in value]
    if not isinstance(value, dict):
        return value
    usual = usual_of(key, value)
    return {
        name: without_usual(entry, name)
        for name, entry in value.items()
        if not (name in usual and usual[name] == entry and type(usual[name]) is type(entry))
    }


def with_usual(value, key=""):
    if isinstance(value, list):
        return [with_usual(entry) for entry in value]
    if not isinstance(value, dict):
        return value
    return {**usual_of(key, value), **{name: with_usual(entry, name) for name, entry in value.items()}}


def has_all(whole, kept):
    """Whether `whole` says what `kept` does; it can say the usual where that says nothing."""
    if isinstance(kept, dict):
        return isinstance(whole, dict) and all(name in whole and has_all(whole[name], kept[name]) for name in kept)
    if isinstance(kept, list):
        return isinstance(whole, list) and len(whole) == len(kept) and all(map(has_all, whole, kept))
    return whole == kept


def _row(said, who, message):
    """[ms, "a<", method, params], after which come a request's id and what the relay cut from it;
    [ms, "a<", id, {result | error}] for an answer. `<` came from the server."""
    if "method" in message:
        row = [said, who, message["method"], message.get("params")]
        return row + [message[name] for name in ("id", "_cut") if name in message]
    return [said, who, message["id"], {name: value for name, value in message.items() if name != "id"}]


def _short_names(names):
    """Connections by one letter that none has, but for those with a short name."""
    free = [letter for letter in "abcdefghijklmnopqrstuvwxyz" if letter not in names]
    return {name: name if len(name) < 3 else free.pop(0) for name in names}


def for_engine(entries):
    names = _short_names(list(dict.fromkeys(entry["client"] for entry in entries)))
    asked, rows = {}, []
    for entry in entries:
        message, is_servers = entry["message"], entry["from"] == "server"
        method, who = message.get("method"), (entry["client"], json.dumps(message.get("id")))
        # A line with a type is between the daemon and its relay: no word of the server's.
        if method in UNTOLD_NOTES or not method and "type" in message:
            continue
        if not is_servers and method and "id" in message:
            asked[who] = method
        if is_servers and not method and asked.get(who) in UNTOLD_ANSWERS:
            continue
        kept = slim(message)
        small = without_usual(kept)
        if not has_all(with_usual(small), kept):
            raise SystemExit(f"a sample would say something else than the recording: {dense(kept)[:300]}")
        rows.append(dense(_row(entry["ms"], names[entry["client"]] + ("<" if is_servers else ">"), small)))
    text = "\n".join(rows)
    if re.search(r"#\d", text):
        raise SystemExit("a recording has a # with a number, which a sample keeps for the ids")
    often = [one for one, count in collections.Counter(ID.findall(text)).items() if count > 1]
    numbers = {one: f"#{at + 1}" for at, one in enumerate(often)}
    head = {"ids": often}
    long = {short: name for name, short in names.items() if short != name}
    head.update({"clients": long} if long else {})
    return f"{dense(head)}\n{ID.sub(lambda found: numbers.get(found[0], found[0]), text)}\n"


# ---- for cm-daemon ----


def _plain(value):
    if isinstance(value, dict):
        made_up = {"installationId": "00000000-0000-4000-8000-000000000000"}
        return {name: made_up.get(name, _plain(inner)) for name, inner in value.items() if name != "emittedAtMs"}
    return [_plain(inner) for inner in value] if isinstance(value, list) else value


def _keys_in(value):
    if isinstance(value, dict):
        return {value["clientId"]} if value.get("clientId") else set().union(*map(_keys_in, value.values()))
    return set().union(*map(_keys_in, value)) if isinstance(value, list) else set()


def _with_key(value, old, new):
    if isinstance(value, dict):
        return {
            name: new if name in ("clientId", "clientUserMessageId") and inner == old else _with_key(inner, old, new)
            for name, inner in value.items()
        }
    return [_with_key(inner, old, new) for inner in value] if isinstance(value, list) else value


def _no_key_twice(entries):
    """The scene's client counts anew in a copy. No window of the app uses a key twice, and the
    daemon would not send a message whose key the history has."""
    taken, renamed = set(), {}
    for entry in entries:
        message = entry["message"]
        key = (message.get("params") or {}).get("clientUserMessageId") if entry["from"] == "client" else None
        if key in taken:
            renamed[key] = f"{key}b"
        for old, new in renamed.items():
            message = _with_key(message, old, new)
        taken |= _keys_in(message.get("result"))
        yield {**entry, "message": message}


def for_daemon(entries):
    """`{relay: its sample}`; what the scene asked the server without one is not in it."""
    runs = {}
    for entry in entries:
        runs.setdefault(entry["client"], []).append(entry)
    made = {}
    for name, run in runs.items():
        if not any(entry["message"].get("type") == "init" for entry in run):
            continue
        # The scene asks at once, the daemon only a relay that is ready.
        ready = next((entry for entry in run if entry["message"].get("type") == "ready"), None)
        if ready:
            run.remove(ready)
            run.insert(1 if run[0]["message"].get("type") == "init" else 2, ready)
        pieces, lines = collections.Counter(), []
        for entry in _no_key_twice(run):
            message = entry["message"]
            method = message.get("method", "")
            if method == "deprecationNotice":
                continue
            if method.lower().endswith("delta"):
                pieces[message["params"]["itemId"]] += 1
                if pieces[message["params"]["itemId"]] > PIECES:
                    continue
            lines.append(dense({"from": entry["from"], "message": _plain(message)}))
        made[name] = "\n".join(lines) + "\n"
    return made


# ---- comparing two recordings ----

# Fields that say one of a few things.
STATES = {"type", "status", "kind", "phase", "mode", "itemsView", "codexErrorInfo", "delivery", "source"}


def _collect(value, place, found, key=""):
    if isinstance(value, dict):
        kind = f"({value['type']})" if isinstance(value.get("type"), str) else ""
        for name, inner in with_usual(value, key).items():
            known = "*" if ID.fullmatch(name) or "/" in name else name
            _collect(inner, f"{place}{kind}.{known}", found, name)
    elif isinstance(value, list):
        for inner in value:
            _collect(inner, f"{place}[]", found)
    else:
        what = value if key in STATES and isinstance(value, str) else type(value).__name__
        found.add(f"{place}: {what}")


def _said(sample):
    """`(connection, whether the server says it, method, params, id)` and `(…, None, answer, id)`."""
    for line in map(json.loads, sample.splitlines()):
        if isinstance(line, list):
            _, who, what, said, *more = line
            is_message = isinstance(what, str)
            number = next((one for one in more if not isinstance(one, list)), None) if is_message else what
            yield who[:-1], who.endswith("<"), what if is_message else None, said, number
        elif "message" in line and "type" not in line["message"]:
            message = line["message"]
            method = message.get("method")
            said = message.get("params") if method else {k: v for k, v in message.items() if k != "id"}
            yield "", line["from"] == "server", method, said, message.get("id")


def forms(sample):
    """Everything the server says in a sample, by its place and kind. Two recordings of a scene
    never have the same words and times, but they do have the same forms."""
    asked, found = {}, set()
    for name, is_servers, method, said, number in _said(sample):
        if not is_servers:
            asked[name, json.dumps(number)] = method
        elif method:
            _collect(said, method, found)
        else:
            _collect(said, f"{asked.get((name, json.dumps(number)), 'an answer')} ->", found)
    return found


# ---- where they are ----


def _made(scene, recording):
    """`{path: text}` for the samples there are of a scene."""
    if not recording.exists():
        return {}
    entries = [json.loads(line) for line in recording.read_text(encoding="utf-8").splitlines()]
    engines = ENGINE / "samples" / f"{scene}.jsonl"
    made = {engines: for_engine(entries)} if engines.exists() else {}
    if scene in RELAYED:
        made.update({DAEMON / f"{name}.jsonl": text for name, text in for_daemon(entries).items()})
    return {path: text for path, text in made.items() if path.exists()}


def every():
    return sorted([*(ENGINE / "samples").glob("*.jsonl"), *DAEMON.glob("*.jsonl")])


def known():
    """The forms of all that the server says in any sample there is."""
    return set().union(*(forms(path.read_text(encoding="utf-8")) for path in every()))


def compare(recordings):
    """What the server says no longer and what it says for the first time: the forms, each with its
    scenes. `recordings` by scene. They are looked at together, and next to all the samples: whether
    a scene still hears what comes just as it ends differs from go to go."""
    before, now = {}, {}
    for scene, recording in recordings.items():
        for path, text in _made(scene, recording).items():
            sample = path.read_text(encoding="utf-8")
            # An empty one is yet to be written.
            for said, found in ((sample, before), (text if sample else "", now)):
                for form in forms(said):
                    found.setdefault(form, []).append(scene)
    gone = {form: before[form] for form in sorted(before) if form not in now}
    elsewhere = known()
    return gone, {form: now[form] for form in sorted(now) if form not in elsewhere}


def keep(scene, recording):
    for path, text in _made(scene, recording).items():
        path.write_text(text, encoding="utf-8")
        print(f"  {path.relative_to(REPO)}", flush=True)


def write_defaults():
    text = json.dumps({"keys": BY_KEY, "types": BY_TYPE}, indent=2) + "\n"
    (ENGINE / "defaults.json").write_text(text, encoding="utf-8")
