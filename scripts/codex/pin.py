"""The release the app goes with, as `release.rs` has it: the only place in the app that says so."""

import re

VERSION = re.compile(r'(pub\(crate\) const VERSION: &str = ")([^"]+)(";\n)')
EARLIER = re.compile(r"(pub\(super\) const EARLIER: &\[&str\] = &\[)([^\]]*)(\];\n)")
DOWNLOADS = re.compile(r'(pub\(super\) const DOWNLOADS: &str =\s+")([^"]+)(";\n)')
UNPACKED = re.compile(r"(pub\(super\) const UNPACKED_BYTES: u64 = )([\d_]+)(;\n)")
PACKAGES = re.compile(r"(pub\(super\) const PACKAGES: \[Package<'static>; )(\d+)(\] = \[\n)(.*?)(^\];\n)", re.S | re.M)
WIDTH = 100
# Room to grow, so that the installer never runs out of a disk it found large enough.
SPARE = 1.1
STEP = 50_000_000


def _one(pattern, text):
    found = pattern.findall(text)
    if len(found) != 1:
        raise SystemExit(f"release.rs is written in another way: {len(found)} places for {pattern.pattern}")
    return found[0]


def version(text):
    return _one(VERSION, text)[1]


def earlier(text):
    return re.findall(r'"([^"]+)"', _one(EARLIER, text)[1])


def _package(package):
    return (
        "    Package {\n"
        f'        machine: "{package.machine}",\n'
        f'        kind: "{package.kind}",\n'
        f"        bytes: {package.bytes:_},\n"
        f'        sha256: "{package.sha256}",\n'
        "    },\n"
    )


def _list(versions):
    """As rustfmt has it: on one line, or as many on each as there is room for."""
    items = [f'"{one}"' for one in versions]
    if len(f"pub(super) const EARLIER: &[&str] = &[{', '.join(items)}];") <= WIDTH:
        return ", ".join(items)
    lines = [""]
    for item in items:
        if len(f"    {lines[-1]} {item},") > WIDTH:
            lines.append("")
        lines[-1] += f"{' ' if lines[-1] else ''}{item},"
    return "\n" + "".join(f"    {line}\n" for line in lines)


def rewritten(text, new, others, downloads, packages, unpacked):
    """`release.rs` for another release; `others` will do as well, and `unpacked` is what the
    larger of its packages takes."""
    room = -(-int(unpacked * SPARE) // STEP) * STEP
    for pattern, value in (
        (VERSION, new),
        (EARLIER, _list(others)),
        (DOWNLOADS, downloads),
        (UNPACKED, f"{room:_}"),
    ):
        _one(pattern, text)
        text = pattern.sub(lambda found, value=value: f"{found[1]}{value}{found[3]}", text)
    _one(PACKAGES, text)
    listed = "".join(_package(package) for package in packages)
    return PACKAGES.sub(lambda found: f"{found[1]}{len(packages)}{found[3]}{listed}{found[5]}", text)
