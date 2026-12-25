"""What a Codex release can do, put flat: a name for each method, field, kind, value, setting,
command and feature, and in a few words what it is. Two releases can then be compared name by
name, and the record of the one the app goes with is kept beside this file (`protocol.json`)."""

import json
import re

SPEAKERS = {
    "ClientRequest": "asked by us",
    "ClientNotification": "told by us",
    "ServerRequest": "asked by Codex",
    "ServerNotification": "told by Codex",
}
# Where the answer's type is not named after the question's.
ANSWERS = {
    "account/logout": "LogoutAccountResponse",
    "account/rateLimits/read": "GetAccountRateLimitsResponse",
    "config/mcpServer/reload": "McpServerRefreshResponse",
}
GROUPS = ("methods", "types", "settings", "commands", "features")


def _definitions(schema):
    """Every named type of both halves of the protocol: the newer one has a level of its own."""
    for name, definition in schema.get("definitions", {}).items():
        if name in ("v1", "v2") and "type" not in definition:
            yield from definition.items()
        elif name not in SPEAKERS and not name.startswith("JSONRPC"):
            yield name, definition


def _text(node):
    """What a place holds."""
    if not isinstance(node, dict):
        return "any"
    if "$ref" in node:
        return node["$ref"].rsplit("/", 1)[1]
    if len(node.get("allOf", [])) == 1:
        return _text(node["allOf"][0])
    for union in ("anyOf", "oneOf"):
        if union in node:
            return "|".join(sorted({_text(one) for one in node[union]}))
    if "const" in node:
        return json.dumps(node["const"])
    if "enum" in node:
        return "|".join(sorted(json.dumps(value) for value in node["enum"]))
    kind = node.get("type")
    if isinstance(kind, list):
        return "|".join(sorted(_text({**node, "type": one}) for one in kind))
    if kind == "array":
        return f"[{_text(node.get('items'))}]"
    if kind == "object" and isinstance(node.get("additionalProperties"), dict):
        return "{" + _text(node["additionalProperties"]) + "}"
    return kind or "any"


def _kind(variant):
    """What tells one kind of a union from the others: a field that can only have one value, or
    being its only field."""
    fields = variant.get("properties", {})
    for node in fields.values():
        if isinstance(node, dict) and len(node.get("enum", [])) == 1:
            return node["enum"][0]
    return "+".join(sorted(fields))


def _put(facts, place, node):
    needed = node.get("required", [])
    for name, inner in node.get("properties", {}).items():
        facts[f"{place}.{name}"] = _text(inner) + ("" if name in needed else "?")
        if isinstance(inner, dict) and "properties" in inner:
            _put(facts, f"{place}.{name}", inner)
    for value in node.get("enum", []):
        facts[f"{place}={value}"] = "value"
    for one in node.get("oneOf", node.get("anyOf", [])):
        if "properties" in one:
            _put(facts, f"{place}({_kind(one)})", one)
        elif "enum" in one:
            _put(facts, place, one)
        else:
            facts[f"{place}|{_text(one)}"] = "kind"


def flat(schema, top=None):
    """`Turn.status`, `TurnStatus=completed`, `ThreadItem(agentMessage).text` and so on, each with
    what it holds; a `?` at the end says that it can be missing."""
    facts = {}
    for name, definition in _definitions(schema):
        before = len(facts)
        _put(facts, name, definition)
        if len(facts) == before:
            facts[name] = _text(definition)
    if top:
        _put(facts, top, schema)
    return facts


def methods(schema):
    """Each method with who says it, what is said with it and what answers it."""
    types = dict(_definitions(schema))
    found = {}
    for part, speaker in SPEAKERS.items():
        for one in schema["definitions"][part]["oneOf"]:
            method = one["properties"]["method"]["enum"][0]
            said = _text(one["properties"].get("params"))
            answer = ANSWERS.get(method) or re.sub("Params$", "Response", said)
            is_answered = answer in types and speaker.startswith("asked")
            found[method] = f"{speaker}: {said}" + (f" -> {answer}" if is_answered else "")
    return found


def commands(helps):
    """The commands and options of `{command: what it says with --help}`."""
    found = {}
    for command, text in helps.items():
        listed = re.search(r"^Commands:\n((?:[ ]+.*\n)+)", text, re.M)
        for name in re.findall(r"^  ([a-z][\w-]*)", listed.group(1) if listed else "", re.M):
            found[f"{command} {name}"] = "command"
        for name, value in re.findall(r"^ +(?:-\w, )?(--[a-z][\w-]*)(.*)$", text, re.M):
            found[f"{command} {name}"] = f"option{value.rstrip()}"
    return found


def features(text):
    """Each feature of `codex features list` with its stage and whether it is on by itself."""
    lines = [line.split() for line in text.splitlines()]
    return {
        name: f"{' '.join(stage)}, {'on' if state == 'true' else 'off'}"
        for name, *stage, state in (line for line in lines if len(line) >= 3)
        if state in ("true", "false")
    }


def record(version, schema, settings, helps, listed):
    kept = flat(settings, top="config").items()
    return {
        "version": version,
        "methods": methods(schema),
        "types": flat(schema),
        # The features have a group of their own.
        "settings": {name: what for name, what in kept if ".features." not in name},
        "commands": commands(helps),
        "features": features(listed),
    }


def names(one):
    """`{(group, name): what it is}` of a record."""
    return {(group, name): what for group in GROUPS for name, what in one.get(group, {}).items()}


def differences(old, new):
    """`{(group, name): (what it was, what it is)}`, with None for what is not there."""
    before, after = names(old), names(new)
    return {
        key: (before.get(key), after.get(key))
        for key in sorted(before.keys() | after.keys())
        if before.get(key) != after.get(key)
    }


def with_earlier(new, others):
    """The new record, and what each release of `others` has otherwise: None for what it lacks."""
    seen = {}
    for one in others:
        otherwise = {}
        for (group, name), (was, _) in differences(one, new).items():
            otherwise.setdefault(group, {})[name] = was
        seen[one["version"]] = otherwise
    return {**new, "earlier": seen}


def earlier(one, version):
    """The whole record of an earlier release, out of the one that `with_earlier` made."""
    whole = {"version": version}
    for group in GROUPS:
        facts = {**one[group], **one["earlier"][version].get(group, {})}
        whole[group] = {name: what for name, what in facts.items() if what is not None}
    return whole


def write(one, path):
    path.write_text(json.dumps(one, indent=1, sort_keys=True, ensure_ascii=False) + "\n", encoding="utf-8")


def read(path):
    return json.loads(path.read_text(encoding="utf-8"))
