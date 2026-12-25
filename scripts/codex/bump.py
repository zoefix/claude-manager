#!/usr/bin/env python3
"""Changes the official Codex release that Claude Manager goes with, or says why it cannot be.

  bump.py VERSION     looks the release up, downloads its packages for both kinds of machine and
                      checks them. It asks the program in them for its protocol and compares that
                      with `protocol.json`, and has it go through every scene of `scenes.py`. When
                      all that the app relies on is still so, and is so in the releases accounts
                      may still have as well, it writes `release.rs`, `protocol.json`, the samples
                      of the Rust tests and THIRD-PARTY-NOTICES.md. Otherwise it writes nothing.
  bump.py --behind    how old the release is beside the newest one; only a reminder

`--without VERSION` leaves out an earlier release: its accounts cannot use Codex until the new
one is downloaded. `--look` only compares the protocols, and writes nothing in any case. What a
release has otherwise than the app uses it, and somebody found to be fine, is written with the
reason in `decided.json`: {release: {name: reason}}.

Needs Linux (the program only runs in bubblewrap, without a network), zstd, and about 2 GB for
what it keeps below target/codex. What to run again before the change goes in: docs/codex.md.
"""

import argparse
from concurrent.futures import ThreadPoolExecutor
import json
from pathlib import Path
import platform
import re
import sys

sys.path.insert(0, str(Path(__file__).resolve().parent))
import official  # noqa: E402
import pin  # noqa: E402
import protocol  # noqa: E402
import scenes  # noqa: E402
import uses  # noqa: E402

HERE = Path(__file__).resolve().parent
REPO = HERE.parent.parent
RELEASE = REPO / "crates/cm-instance/src/codex/release.rs"
RECORD = HERE / "protocol.json"
DECIDED = HERE / "decided.json"
NOTICES = REPO / "THIRD-PARTY-NOTICES.md"
# What the notices say about Codex.
SECTION = re.compile(r"^### OpenAI Codex\n.*?(?=^##)", re.S | re.M)


def say(text=""):
    print(text, flush=True)


def decided():
    return json.loads(DECIDED.read_text(encoding="utf-8")) if DECIDED.exists() else {}


def undecided(ours, theirs, found, reasons, says=None):
    """What `theirs` has otherwise than the app uses it in `ours`, but for what somebody found to
    be fine. `says` has the words of the app's that each release says as well."""
    apart = uses.otherwise(ours, theirs, found)
    if says:
        known = uses.sentences(found)
        for one in sorted(says[ours["version"]] - says[theirs["version"]]):
            apart[f'"{one}"'] = ("said", None, known[one])
    fine = reasons.get(theirs["version"], {})
    return {name: what for name, what in apart.items() if name not in fine}


def section(text):
    found = SECTION.findall(text)
    if len(found) != 1:
        raise SystemExit(f"{NOTICES.name} has {len(found)} sections about Codex")
    return found[0]


def plain(text):
    """Without what only looks different, such as another kind of space."""
    return " ".join(text.split())


# ---- a release from OpenAI's page to its record ----


def fetched(release, cache):
    """The folder with this machine's package, and what the larger of them takes unpacked. Every
    package is downloaded and gone through: the page gives one checksum for each."""
    packages = {}
    for package in release.packages:
        say(f"  {package.name}, {package.bytes / 1e6:.0f} MB")
        archive = official.download(package, official.address(release.version, package), cache)
        packages.setdefault(package.machine, []).append(archive)
    with ThreadPoolExecutor() as pool:
        sizes = list(pool.map(lambda one: official.check(release.version, *one), packages.items()))
    own = packages[platform.machine()][0]
    return official.unpack(own, cache / "unpacked"), max(sizes)


def recorded(version, place):
    program = official.Program(place)
    if program.version() != version:
        raise SystemExit(f"the program says that it is Codex {program.version()}, not {version}")
    settings = official.settings(version)
    return protocol.record(version, program.schema(), settings, program.helps(), program.features())


# ---- what is said about it ----


def lines(apart):
    for name, (was, now, *files) in apart.items():
        say(f"  {name}: {was or 'not there'} -> {now or 'not there'}")
        for path in files[0][:3] if files else []:
            say(f"      {path}")
        if files and len(files[0]) > 3:
            say(f"      and {len(files[0]) - 3} more")


def tell_differences(old, new, found):
    """All that is there now and was not, and the other way round, what the app touches first."""
    near = uses.touched(old, found) | uses.touched(new, found)
    apart = protocol.differences(old, new)
    for title, wanted in (("Where this app reads or writes", True), ("Elsewhere", False)):
        chosen = {name: apart[group, name] for group, name in apart if ((group, name) in near) is wanted}
        say(f"\n{title}: {len(chosen) or 'nothing else'}")
        lines(chosen)


def blocked(old, new, others, found, reasons, says):
    """Says what stands in the way, and whether anything does."""
    lost = undecided(old, new, found, reasons, says) if old["version"] != new["version"] else {}
    if lost:
        say(f"\nCodex {new['version']} does not have this as the app uses it:")
        lines(lost)
    lacking = {one["version"]: undecided(new, one, found, reasons, says) for one in others}
    for version, apart in lacking.items():
        if apart:
            say(f"\nAccounts go on with Codex {version} until they have the new one, and there it is otherwise:")
            lines(apart)
            say(f"  (--without {version}: these accounts cannot use Codex until the new one is downloaded)")
    return bool(lost) or any(lacking.values())


def behind():
    """Never a reason to stop anything: without a network it says just that."""
    version = pin.version(RELEASE.read_text(encoding="utf-8"))
    try:
        newest = official.newest(timeout=10)
        if newest.version == version:
            return say(f"Codex {version} is the newest release.")
        days = (newest.published - official.published(version, timeout=10)).days
    except (OSError, ValueError, KeyError) as error:
        return say(f"Codex {version}: no word from GitHub on newer releases ({error})")
    say(f"Codex {version} is {days} days older than the newest release, {newest.version}: scripts/codex/bump.py")


# ---- the change ----


def bump(version, without, cache, is_look):
    source = RELEASE.read_text(encoding="utf-8")
    notices = NOTICES.read_text(encoding="utf-8")
    pinned, earlier = pin.version(source), pin.earlier(source)
    said, reasons = section(notices), decided()
    old = protocol.read(RECORD) if RECORD.exists() else None
    if version != pinned and (not old or old["version"] != pinned):
        raise SystemExit(f"{RECORD.name} is not about Codex {pinned}: run `bump.py {pinned}` first")
    say(f"Codex {version}")
    release = official.look_up(version)
    place, unpacked = fetched(release, cache / version)
    new = recorded(version, place)
    old = old or {**new, "earlier": {}}

    others = [protocol.earlier(old, one) for one in earlier]
    others += [old] if version != pinned else []
    others = [one for one in others if one["version"] not in without]
    found = uses.sources(REPO, {**old["methods"], **new["methods"]})
    if version != pinned:
        tell_differences(old, new, found)
    if plain(official.notice(version)) not in plain(said):
        say(f"\nThe NOTICE of Codex {version} is not the one in {NOTICES.name}: take it over")
    names = [one["version"] for one in others]
    places = {version: place, **{one: official.place_of(one, cache) for one in {pinned, *names} - {version}}}
    known = uses.sentences(found)
    says = {one: official.Program(at).says(known) for one, at in places.items()}
    if blocked(old, new, others, found, reasons, says):
        say("\nNothing is written. Change the app, or write in decided.json why it is fine as it is.")
        return 1
    if is_look:
        say("\nThe protocol does not stand in the way. Nothing is written.")
        return 0

    folder = scenes.new_folder(cache)
    results = {}
    for one in (version, *names):
        say(f"\nThe scenes with Codex {one}")
        before = places[pinned if one == version else version].resolve()
        results[one] = scenes.rehearse(places[one].resolve(), folder / one, before=before)
    if any(result.wrong for its in results.values() for result in its):
        say("\nNothing is written. Change the app, or the scene if the app does not rely on that.")
        return 1

    downloads = official.DOWNLOADS + version
    RELEASE.write_text(pin.rewritten(source, version, names, downloads, release.packages, unpacked), encoding="utf-8")
    protocol.write(protocol.with_earlier(new, others), RECORD)
    NOTICES.write_text(notices.replace(said, said.replace(pinned, version)), encoding="utf-8")
    scenes.keep(results[version])
    say(f"\nThe app goes with Codex {version} now. The unpacked package is in {place}")
    say("Before this goes in, run again what docs/codex.md lists.")
    return 0


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("version", nargs="?")
    parser.add_argument("--behind", action="store_true")
    parser.add_argument("--without", action="append", default=[], metavar="VERSION")
    parser.add_argument("--look", action="store_true")
    parser.add_argument("--cache", type=Path, default=official.default_cache())
    given = parser.parse_args()
    if given.behind:
        return behind()
    if not given.version or not re.fullmatch(r"\d+\.\d+\.\d+(-[a-z]+\.\d+(\.\d+)*)?", given.version):
        parser.error("say which release, such as 0.180.0")
    if platform.system() != "Linux":
        parser.error("the official program only runs in a box, which needs Linux")
    return bump(given.version, given.without, given.cache, given.look)


if __name__ == "__main__":
    sys.exit(main())
