#!/usr/bin/env python3
"""Rehearses what the app relies on with the official Codex: scenes with a made-up model and
made-up accounts, offline, each in a box and a home of its own.

  scenes.py [SCENE]...           every one without a name, with the release the app goes with
  scenes.py --package FOLDER     with another release, unpacked; bump.py does that
  scenes.py --before FOLDER      and with the one that an account has until then
  scenes.py --record [SCENE]...  also writes what was said into the samples of the Rust tests

A scene checks each thing itself, and names the files that rely on it. One that goes wrong is
tried once more on its own, as a computer with other work can be too slow for it; it is said when
what a scene waited for never came. What the server says in another form than in the samples is
listed too, for a person to look at.

Needs Linux and bubblewrap; downloads the release (150 MB) unless bump.py left it in its cache.
"""

import argparse
import ast
from collections import namedtuple
from concurrent.futures import ThreadPoolExecutor, as_completed
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
import time

sys.path.insert(0, str(Path(__file__).resolve().parent))
import box  # noqa: E402
import official  # noqa: E402
import pin  # noqa: E402
import samples  # noqa: E402

HERE = Path(__file__).resolve().parent
REPO = HERE.parent.parent
BED = HERE / "bed"
GUEST = REPO / "apps/desktop/guest"
SERVICE = REPO / "crates/cm-instance/src/codex"
RELEASE = SERVICE / "release.rs"
# Longer than any of them takes, on a busy computer too.
LIMIT = 900
# They measure, or need the whole computer.
ALONE = re.compile(r"^# alone\b", re.M)
WRONG = re.compile(r"^WRONG (.*)$", re.M)
LATE = re.compile(r"^LATE\b", re.M)
RELIES = re.compile(r"\b[\w.-]+(?:/[\w.-]+)+")

Result = namedtuple("Result", "name seconds wrong said late", defaults=[False])


def say(text=""):
    print(text, flush=True)


def every():
    return sorted(path.stem for path in (BED / "scenes").glob("*.py"))


def source(name):
    return (BED / "scenes" / f"{name}.py").read_text(encoding="utf-8")


def about(name):
    """What a scene looks at, and the files of the app that rely on it."""
    looks, _, relies = (ast.get_docstring(ast.parse(source(name))) or "").partition("Relied on by")
    return " ".join(looks.split()), RELIES.findall(relies)


def play(name, package, before, folder):
    """One go at a scene. What it got wrong, the file with all that it said, and whether it waited in vain."""
    # Not in the cache: that can be in a folder shared with a Mac, which is slow.
    home, out = Path(tempfile.mkdtemp(prefix="codex-scene-")), folder / "out"
    for made in (home / "work", out):
        made.mkdir(parents=True)
    said = out / f"{name}.txt"
    binds = ["--ro-bind", str(BED), "/bed/bed", "--ro-bind", str(GUEST), "/bed/guest"]
    binds += ["--ro-bind", str(SERVICE), "/bed/service"]
    binds += ["--ro-bind", str(before), "/opt/codex-before", "--bind", str(out), "/out"]
    env = {"PYTHONPATH": "/bed", "PYTHONDONTWRITEBYTECODE": "1", "PYTHONUNBUFFERED": "1", "BED_OUT": "/out"}
    line = box.words(package, home, "python3", f"/bed/bed/scenes/{name}.py", binds=binds, env=env)
    began = time.monotonic()
    with said.open("wb") as file:
        try:
            code = subprocess.run(
                line, stdin=subprocess.DEVNULL, stdout=file, stderr=subprocess.STDOUT, timeout=LIMIT
            ).returncode
        except subprocess.TimeoutExpired:
            code = f"nothing after {LIMIT} s"
    seconds = time.monotonic() - began
    # The server may have made a copy of the whole program there.
    shutil.rmtree(home, ignore_errors=True)
    text = said.read_text(encoding="utf-8", errors="replace")
    wrong = WRONG.findall(text)
    if code and not wrong:
        wrong = [f"it broke off ({code}): {text.strip().splitlines()[-1] if text.strip() else 'not a word'}"]
    return Result(name, seconds, wrong, said, bool(LATE.search(text)))


def tell(result):
    say(f"  {'WRONG' if result.wrong else 'ok   '} {result.name:24} {result.seconds:5.1f} s")


def rehearse(package, folder, names=None, at_once=None, before=None):
    """Runs the scenes and says how each goes. Those that went wrong twice are explained. `before`
    is the release an account has until then."""
    names, before = names or every(), before or package
    alone = [name for name in names if ALONE.search(source(name))]
    results = {}
    with ThreadPoolExecutor(at_once or (os.cpu_count() or 1) + 1) as pool:
        played = [pool.submit(play, name, package, before, folder / name) for name in names if name not in alone]
        for one in as_completed(played):
            results[one.result().name] = one.result()
            tell(one.result())
    for name in alone:
        results[name] = play(name, package, before, folder / name)
        tell(results[name])
    for name in [name for name in names if results[name].wrong]:
        results[name] = play(name, package, before, folder / f"{name}-again")
        tell(results[name])
    wrong = [results[name] for name in names if results[name].wrong]
    for result in wrong:
        looks, relies = about(result.name)
        say(f"\n{result.name}: {looks}")
        for what in result.wrong:
            say(f"  no longer so: {what}")
        if result.late:
            say("  Something did not come in time. If the computer is busy, that can be all: try again once it is idle.")
        for path in relies:
            say(f"  relied on by {path}")
        say(f"  all that it said: {result.said}")
    others = samples.compare({name: results[name].said.with_suffix(".jsonl") for name in names})
    for title, forms in zip(("Said no longer", "Said for the first time"), others):
        say(f"\n{title}, next to the samples: {len(forms) or 'nothing'}")
        for form, where in forms.items():
            say(f"  {form}    ({', '.join(where[:3])}{', …' if len(where) > 3 else ''})")
    say(f"\n{len(names) - len(wrong)} of {len(names)} scenes go as the app relies on")
    return [results[name] for name in names]


def keep(results):
    """Makes the samples out of what was said just now."""
    for result in results:
        samples.keep(result.name, result.said.with_suffix(".jsonl"))


def new_folder(cache):
    return cache.resolve() / "scenes" / f"{time.strftime('%m%d-%H%M%S')}-{os.getpid()}"


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("names", nargs="*", metavar="SCENE")
    parser.add_argument("--package", type=Path)
    parser.add_argument("--before", type=Path)
    parser.add_argument("--record", action="store_true")
    parser.add_argument("--at-once", type=int)
    parser.add_argument("--cache", type=Path, default=official.default_cache())
    given = parser.parse_args()
    unknown = sorted(set(given.names) - set(every()))
    if unknown:
        parser.error(f"there is no scene called {', '.join(unknown)}")
    package = given.package or official.place_of(pin.version(RELEASE.read_text(encoding="utf-8")), given.cache)
    before = given.before and given.before.resolve()
    results = rehearse(package.resolve(), new_folder(given.cache), given.names, given.at_once, before)
    if given.record:
        keep([result for result in results if not result.wrong])
    return any(result.wrong for result in results)


if __name__ == "__main__":
    sys.exit(main())
