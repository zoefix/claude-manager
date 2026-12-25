"""What a walk has the offline model say besides its orders: `lines.json` in its folder.

A list, read anew for each request. The first entry counts whose `begins` the last message to the
model begins with, and whose `has` it holds, if there is one. `then` has a step for each time the
tools gave something back since, and stays at the last:

  {"say": "some words"}
  {"call": "mcp__cm__start_session", "with": {"title": "some words"}}

In it `{id}` is the last id the conversation was told that a sub-session goes by, and `{task}` the
last of a task of the crew.
"""
import json
import re

TOLD = {"{id}": re.compile(r"\(id ([A-Za-z0-9_-]+)\)"), "{task}": re.compile(r"\((t[a-z0-9]{5})\)")}


def find(folder, said):
    """The entry for a message; None for one it has no lines for."""
    place = folder / "lines.json"
    entries = json.loads(place.read_text(encoding="utf-8")) if said and place.exists() else []
    return next((each for each in entries if said.startswith(each["begins"]) and each.get("has", "") in said), None)


def step(entry, given, conversation):
    """What it does once the tools gave something back `given` times."""
    now = json.dumps(entry["then"][min(given, len(entry["then"]) - 1)])
    told = json.dumps(conversation, ensure_ascii=False)
    for name, pattern in TOLD.items():
        found = pattern.findall(told)
        now = now.replace(name, found[-1] if found else "")
    return json.loads(now)
