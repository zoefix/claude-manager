"""A tool server that the machine's settings and the person's own reach in two ways: no conversation opens, and the
words name the server but no file. With the same way in both, or once one of them is gone, all is well.

Relied on by crates/cm-daemon/src/chat/codex/breakage.rs, crates/cm-instance/src/codex/settings.rs
"""
import os

from bed.scene import CODEX_HOME, Scene

BY_COMMAND = '[mcp_servers.half]\ncommand = "python3"\nargs = ["-B", "/bed/bed/mcp_server.py"]\n'
BY_ADDRESS = '[mcp_servers.half]\nurl = "http://127.0.0.1:9/mcp"\n'

s = Scene("servers_clash", model="gpt-5.5")
os.makedirs("/etc/codex", exist_ok=True)
with open(f"{CODEX_HOME}/config.toml", encoding="utf-8") as file:
    own = file.read()


def opening(machines, persons):
    """What a conversation gets that is to open with these settings: the error's words, or none."""
    for path, words in (("/etc/codex/config.toml", machines), (f"{CODEX_HOME}/config.toml", f"{own}\n{persons}")):
        with open(path, "w", encoding="utf-8") as file:
            file.write(words)
    client = s.app()
    params = {"cwd": "/home/lab/work", "approvalPolicy": "on-request", "sandbox": "read-only"}
    said = client.ask("thread/start", params).get("error")
    client.end()
    return said and said["message"]


said = opening(BY_ADDRESS, BY_COMMAND)
s.check("in two ways: it does not open, in the words the app knows for broken settings",
        said and said.startswith("failed to load configuration: "))
s.check("the last of them name the server", said and said.rstrip().endswith("\nin `mcp_servers.half`"))
s.same("in one way it opens", opening(BY_COMMAND, BY_COMMAND), None)
s.same("so it does with the person's alone", opening("", BY_COMMAND), None)
s.end()
