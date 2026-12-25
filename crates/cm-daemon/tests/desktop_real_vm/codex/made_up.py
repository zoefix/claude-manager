"""Sign-ins made up, kept as a person's would be: a key for each agent, which goes to the offline model alone.

usage: made_up.py FOLDER new|trusted|missing    what the folder is to Claude Code, whatever it was
                                                before; missing: the account has Codex alone
"""
import json
import subprocess
import sys
from pathlib import Path

KEY = "made-up-by-the-walk-and-good-for-nothing"
MODEL = "http://127.0.0.1:8123"
WIRE = 'wire_api = "responses"\n'
ASKS = "requires_openai_auth = true\n"
FOLDER, CLAUDE = sys.argv[1:]


def change(place, how):
    found = json.loads(place.read_text(encoding="utf-8")) if place.exists() else {}
    how(found)
    place.parent.mkdir(exist_ok=True)
    place.write_text(json.dumps(found), encoding="utf-8")


def answers(found):
    quiet = {"DISABLE_AUTOUPDATER": "1", "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC": "1"}
    found.setdefault("env", {}).update(ANTHROPIC_BASE_URL=MODEL, ANTHROPIC_API_KEY=KEY, **quiet)


def has_begun(found):
    found["hasCompletedOnboarding"] = True
    found["customApiKeyResponses"] = {"approved": [KEY[-20:]], "rejected": []}
    folders = found.setdefault("projects", {})
    folders.pop(FOLDER, None)
    if CLAUDE == "trusted":
        folders[FOLDER] = {"hasTrustDialogAccepted": True}


settings = Path.home() / ".codex/config.toml"
text = settings.read_text(encoding="utf-8")
if ASKS not in text:
    settings.write_text(text.replace(WIRE, WIRE + ASKS), encoding="utf-8")
subprocess.run(["codex", "login", "--with-api-key"], input=KEY, text=True, check=True, capture_output=True)
if CLAUDE != "missing":
    change(Path.home() / ".claude/settings.json", answers)
    change(Path.home() / ".claude.json", has_begun)
