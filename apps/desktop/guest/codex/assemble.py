"""The relay's program put together as the daemon sends it (`chat/codex/program.rs`, which checks
this list and this loader against its own), for the tests to load and to run."""

import os

HERE = os.path.dirname(os.path.abspath(__file__))
FILES = (
    "../claude-gui/gitrepo.py",
    "../claude-gui/worktrees.py",
    "../claude-gui/files.py",
    "../claude-gui/notes.py",
    "link.py",
    "outbox.py",
    "images.py",
    "pictures.py",
    "leftovers.py",
    "worktrees.py",
    "relay.py",
)
LOADER = 'import json,sys;exec(compile(json.loads(sys.stdin.buffer.readline(1<<22)),"relay","exec"))'


def read_source():
    texts = []
    for name in FILES:
        with open(os.path.join(HERE, name), encoding="utf-8") as file:
            texts.append(file.read())
    return "\n".join(texts)


SOURCE = read_source()
