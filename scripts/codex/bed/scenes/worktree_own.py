"""Where `codex --worktree` puts a worktree of its own: the app lists those by that place, and leaves them alone.

Relied on by apps/desktop/guest/claude-gui/worktrees.py
"""
import re
import subprocess

from bed import daemon
from bed.events import message
from bed.relay import project
from bed.scene import CODEX_HOME, Scene

s = Scene("worktree_own", model="gpt-5.5")
folder = project("app", is_repository=True)


def git(*words):
    who = ["-c", "user.name=Me", "-c", "user.email=me@example.com"]
    return subprocess.run(["git", "-C", folder, *who, *words], capture_output=True, text=True, check=True).stdout


git("commit", "-q", "--allow-empty", "-m", "one")
s.model.reply(message("hello from there", "m1"))
s.show("codex exec --worktree", subprocess.run(
    ["codex", "exec", "--worktree", "say hello"], cwd=folder, capture_output=True, text=True).stdout)
listed = re.findall(r"^worktree (.*)$", git("worktree", "list", "--porcelain"), re.M)
s.same("git lists one more", len(listed), 2)
s.check("below ~/.codex/worktrees, in a folder with an id and there under the project's name",
        re.fullmatch(re.escape(f"{CODEX_HOME}/worktrees/") + r"[^/]+/app", listed[-1]))
daemon.sweep()
s.end()
