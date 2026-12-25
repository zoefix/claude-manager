"""The official program keeps its own background server up to date, unless the settings that nobody overrules say no.

Relied on by crates/cm-instance/src/codex/settings.rs
"""
import json
import os

from bed import daemon
from bed.scene import Scene

REQUIREMENTS = "/etc/codex/requirements.toml"  # the box has an /etc of its own

s = Scene("updates", model="gpt-6.2-sol")
s.step("nothing says no")
started = json.loads(daemon.run("app-server", "daemon", "start").removeprefix("exit 0: "))
# One like 0.181.0-alpha.1 is taken for somebody's own build, which is not kept up to date.
s.same("the updater runs, but not with a release before its time",
       "updater" in daemon.running(), "-" not in started["cliVersion"])
daemon.sweep()

s.step(REQUIREMENTS)
os.makedirs(os.path.dirname(REQUIREMENTS), exist_ok=True)
with open(REQUIREMENTS, "w", encoding="utf-8") as file:
    file.write("[features]\ndaemon_updates = false\n")
s.configure(more="[features]\ndaemon_updates = true\n")
daemon.run("app-server", "daemon", "start")
now = daemon.running()
s.check("the server runs", any(line.startswith("server") for line in now))
s.check("the updater does not, whatever the person's settings say", "updater" not in now)
daemon.sweep()
s.end()
