"""The background server that a plain `codex` starts for itself, and that it comes to ours when that listens first.

Relied on by crates/cm-instance/src/codex/codex-launcher, crates/cm-instance/src/codex/codex-service,
crates/cm-instance/src/codex/service.sh, crates/cm-instance/src/codex/remove.sh
"""
import time

from bed import daemon
from bed.events import message
from bed.scene import CODEX_HOME, Scene
from bed.terminal import Terminal

SOCKET = f"{CODEX_HOME}/app-server-control/app-server-control.sock"
OURS = ["server: codex app-server --listen unix://"]


def talk(screen, words, answer):
    """Something said in the terminal, so that there is a conversation. Whether it was answered."""
    s.model.reply(message(answer, "m"))
    screen.type(words)
    return screen.wait(answer)


def tell(word):
    return daemon.run("app-server", "daemon", word)


s = Scene("daemon", model="gpt-6.2-sol")
s.step("plain `codex` on a new account")
screen = Terminal()
# It copies half a gigabyte first.
s.check("the terminal gets ready", screen.settle())
servers = [line for line in daemon.running() if line.startswith("server")]
s.check("it started a server, from a copy of the program below ~/.codex/packages",
        len(servers) == 1 and servers[0].startswith("server: $CODEX_HOME/packages/"))
s.check("it answers", talk(screen, "say something", "KIWI"))
c = s.join("ours", SOCKET)
s.check("we find that server where ours would listen, and the terminal's conversation in it",
        c.result("thread/loaded/list")["data"])
screen.leave()
time.sleep(1)
s.check("the server stays when the terminal is closed", any(x.startswith("server") for x in daemon.running()))
tell("stop")
daemon.sweep()

s.step("our own server is there first")
server, _ = s.server()
c = s.join("ours", SOCKET)
tell("version")
tell("start")
screen = Terminal()
s.check("the terminal gets ready", screen.settle())
s.check("it answers", talk(screen, "say it again", "MANGO"))
s.check("its conversation is in our server", c.result("thread/loaded/list")["data"])
s.same("nobody started another one", daemon.running(), OURS)
tell("stop")
tell("restart")
s.check("whoever ends or restarts the background server leaves ours alone",
        server.poll() is None and daemon.running() == OURS)
screen.leave()
daemon.sweep()

s.step("codex --no-daemon")
screen = Terminal("--no-daemon")
s.check("the terminal gets ready", screen.settle())
s.same("it does without a server", daemon.running(), [])
screen.leave()
s.end()
