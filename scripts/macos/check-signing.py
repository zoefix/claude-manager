"""Checks how every program in Claude Manager.app is signed (docs/release.md 〈Developer ID 與公證〉).

  check-signing.py <App.app> [--hardened] [--team <Team ID>]

Each Mach-O must carry exactly the entitlements its entitlements file in macos/ grants (most
programs none), and never com.apple.security.get-task-allow. With --hardened, as notarization
requires: the hardened runtime, a secure timestamp, and the same Team ID as the app (--team names
it). Exits 1 and names each problem; reads the signatures only.
"""

import argparse
import concurrent.futures
import os
import plistlib
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
ENTITLEMENTS = ROOT / "macos"
MAGIC = {b"\xcf\xfa\xed\xfe", b"\xfe\xed\xfa\xcf", b"\xca\xfe\xba\xbe", b"\xbe\xba\xfe\xca"}
CORE = "Contents/Resources/browser/Chromium.app"
FORBIDDEN = "com.apple.security.get-task-allow"


def entitlements_file(relative):
    """The entitlements file of the program at <relative> (a path inside the app), or None."""
    if relative == "Contents/MacOS/claude-manager":
        return "app"
    if relative == "Contents/MacOS/cm-sandbox":
        return "qemu"
    if relative == "Contents/Resources/mcp/chrome-devtools/node":
        return "node"
    if relative == CORE + "/Contents/MacOS/Chromium":
        return "chromium"
    if relative.startswith(CORE + "/"):
        bundle = re.search(r"/([^/]+)\.app/Contents/MacOS/[^/]+$", relative)
        if bundle and re.fullmatch(r"Chromium Helper \((?:.+ )?(?:Renderer|GPU)\)", bundle.group(1)):
            return "chromium-jit"
    return None


def expected_entitlements(relative):
    name = entitlements_file(relative)
    if name is None:
        return {}
    with open(ENTITLEMENTS / f"{name}.entitlements", "rb") as stream:
        return plistlib.load(stream)


def programs(app):
    """Every Mach-O file in the bundle, as paths relative to it; links are not followed."""
    found = []
    for folder, directories, files in os.walk(app):
        directories[:] = [name for name in directories if not os.path.islink(os.path.join(folder, name))]
        for name in files:
            path = os.path.join(folder, name)
            if os.path.islink(path):
                continue
            with open(path, "rb") as stream:
                if stream.read(4) in MAGIC:
                    found.append(os.path.relpath(path, app))
    return sorted(found)


def codesign(*arguments):
    return subprocess.run(["/usr/bin/codesign", *arguments], capture_output=True, timeout=60)


def signature(path):
    """(flags, team, timestamped, entitlements) of the signed file at <path>."""
    shown = codesign("--display", "--verbose=2", path)
    if shown.returncode != 0:
        raise ValueError("is not signed")
    text = shown.stderr.decode(errors="replace")
    flags = re.search(r"flags=0x[0-9a-f]+\(([^)]*)\)", text)
    team = re.search(r"^TeamIdentifier=(.+)$", text, re.M)
    listed = codesign("--display", "--entitlements", "-", "--xml", path)
    if listed.returncode != 0:
        raise ValueError("has unreadable entitlements")
    entitlements = plistlib.loads(listed.stdout) if listed.stdout.strip() else {}
    return (set(flags.group(1).split(",")) if flags else set(),
            team.group(1).strip() if team else "not set",
            re.search(r"^Timestamp=", text, re.M) is not None,
            entitlements)


def problems(app, hardened=False, team=None):
    app = Path(app)
    names = programs(app)
    if "Contents/MacOS/claude-manager" not in names:
        return ["Contents/MacOS/claude-manager: missing"]
    found = []
    with concurrent.futures.ThreadPoolExecutor(max_workers=4) as pool:
        signatures = dict(zip(names, pool.map(lambda name: _signature(app / name), names)))
    if team is None:
        main = signatures["Contents/MacOS/claude-manager"]
        if not isinstance(main, str) and main[1] != "not set":
            team = main[1]
    for name in names:
        result = signatures[name]
        if isinstance(result, str):
            found.append(f"{name}: {result}")
            continue
        flags, signed_team, timestamped, entitlements = result
        if FORBIDDEN in entitlements:
            found.append(f"{name}: requests {FORBIDDEN}")
        if entitlements != expected_entitlements(name):
            found.append(f"{name}: entitlements {sorted(entitlements)} instead of "
                         f"{sorted(expected_entitlements(name))}")
        if hardened:
            if "runtime" not in flags:
                found.append(f"{name}: no hardened runtime")
            if not timestamped:
                found.append(f"{name}: no secure timestamp")
            if signed_team in ("", "not set") or signed_team != team:
                found.append(f"{name}: Team ID {signed_team}, not {team or 'one'}")
    return found


def _signature(path):
    try:
        return signature(str(path))
    except (ValueError, subprocess.SubprocessError, plistlib.InvalidFileException) as error:
        return str(error)


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("app", type=Path)
    parser.add_argument("--hardened", action="store_true")
    parser.add_argument("--team")
    options = parser.parse_args()
    if not (options.app / "Contents/Info.plist").is_file():
        sys.exit(f"{options.app} is not an app bundle")
    found = problems(options.app, options.hardened, options.team)
    for line in found[:60]:
        print(line, file=sys.stderr)
    if len(found) > 60:
        print(f"... and {len(found) - 60} more", file=sys.stderr)
    sys.exit(1 if found else 0)


if __name__ == "__main__":
    main()
