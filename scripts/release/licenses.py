"""Writes THIRD-PARTY-LICENSES.txt: the license texts of QEMU and everything linked into it, of
the Rust crates compiled into the programs Claude Manager ships, of the Rust standard library and
musl libc, and of the npm packages the interface bundles, after Claude Manager's own LICENSE and
NOTICE. The end is Codex, which is not in the app: an account's Linux downloads it.

Python's standard library only, and offline: it reads `cargo metadata` and `cargo tree` (both
--frozen), the crate sources Cargo downloaded, apps/desktop/node_modules, the Rust toolchain's
copyright notices, the musl sources Zig carries, and the pinned QEMU sources qemu_source.py keeps
in its cache (qemu_licenses.py). A package whose license this script does not know, or that ships
no license file and has no standard text here, stops it, and so does a QEMU source not in the cache.

    python3 -I licenses.py generate [--output <file>] [--qemu-cache <qemu_source.py's cache>]

docs/release.md says where the file ships.
"""

import argparse
import hashlib
import json
import os
import re
import subprocess
import sys
import tarfile
from html.parser import HTMLParser
from pathlib import Path

# -I leaves this script's folder off sys.path, and its sibling modules live there.
sys.path.insert(0, str(Path(__file__).resolve().parent))
import qemu_licenses  # noqa: E402

ROOT = Path(__file__).resolve().parents[2]
TEXTS = Path(__file__).resolve().parent / "license-texts"
FILE_NAME = "THIRD-PARTY-LICENSES.txt"
RULE = "=" * 80
LINE = "-" * 80

# Every program the releases ship, as Cargo builds it: the justfile's bundle recipe (with
# scripts/macos/vm-assets.sh and Tauri's build) for macOS, release.sh and scripts/windows/package.py
# for Windows. test_licenses.py checks that those scripts still build these.
BUILDS = (
    ("aarch64-apple-darwin", ("cm-cli", "cm-daemon", "cm-hostctl", "cm-plugin-host", "cm-plugin-cli"), ()),
    ("aarch64-apple-darwin", ("cm-vmhelper",), ("--features", "helper")),
    ("aarch64-apple-darwin", ("cm-desktop",), ("--features", "tauri/custom-protocol")),
    ("aarch64-unknown-linux-musl", ("cm-guest-bridge",), ("--no-default-features", "--features", "guest")),
    ("aarch64-unknown-linux-musl", ("cm-desktop-display",), ()),
    ("x86_64-pc-windows-msvc",
     ("cm-cli", "cm-desktop", "cm-daemon", "cm-hostctl", "cm-plugin-host", "cm-plugin-cli",
      "cm-runtime-service"),
     ("--features", "tauri/custom-protocol")),
    ("x86_64-unknown-linux-musl", ("cm-guest-bridge",), ("--no-default-features", "--features", "guest")),
    ("x86_64-unknown-linux-musl", ("cm-desktop-display",), ()),
)

# The licenses a shipped package may be under. Anything else stops the script until someone has
# read it and added it here (with its standard text in license-texts/, should a package without
# license files use it).
ACCEPTED = {
    "0BSD", "Apache-2.0", "BSD-2-Clause", "BSD-3-Clause", "BSL-1.0", "CC0-1.0", "CDLA-Permissive-2.0",
    "ISC", "MIT", "MIT-0", "MPL-2.0", "Unicode-3.0", "Unicode-DFS-2016", "Unlicense", "Zlib",
}
EXCEPTIONS = {"LLVM-exception", "PCRE2-exception", "GCC-exception-3.1"}
OPERATORS = {"AND", "OR", "WITH"}
LICENSE_FILE = re.compile(r"(licen[cs]es?|copying|copyright|notice|unlicense|patents)([^a-z0-9].*)?", re.I)
NOT_TEXT = {".rs", ".js", ".mjs", ".cjs", ".ts", ".json", ".html", ".css", ".map", ".py", ".sh"}
TEXT_LIMIT = 1 << 20


class Failure(Exception):
    pass


# ---- license expressions and texts ----


def alternatives(expression):
    """An SPDX expression (Cargo's old `MIT/Apache-2.0` too) as its alternatives: a list of sets
    of licenses, each set enough on its own. `A WITH exception` counts as A."""
    tokens = re.findall(r"\(|\)|[^\s()]+", expression.replace("/", " OR "))
    position = 0

    def unreadable():
        return Failure(f"has an unreadable license expression {expression!r}")

    def take(expected=None):
        nonlocal position
        if position >= len(tokens) or (expected and tokens[position] != expected):
            raise unreadable()
        position += 1
        return tokens[position - 1]

    def either():
        found = both()
        while position < len(tokens) and tokens[position] == "OR":
            take("OR")
            found = found + both()
        return found

    def both():
        found = single()
        while position < len(tokens) and tokens[position] == "AND":
            take("AND")
            right = single()
            found = [left | other for left in found for other in right]
        return found

    def single():
        if position < len(tokens) and tokens[position] == "(":
            take("(")
            found = either()
            take(")")
            return found
        name = take()
        if name in "()" or name.upper() in OPERATORS:
            raise unreadable()
        if position < len(tokens) and tokens[position] == "WITH":
            take("WITH")
            exception = take()
            if exception not in EXCEPTIONS:
                raise Failure(f"is under {name} WITH {exception}, which licenses.py does not accept")
        return [frozenset([name])]

    found = either()
    if position != len(tokens):
        raise unreadable()
    return found


def license_ids(expression, accepted=ACCEPTED):
    """The licenses of `expression` this package is used under: every alternative made only of
    accepted licenses. Fails when there is none."""
    if not isinstance(expression, str) or not expression.strip():
        raise Failure("names no license")
    usable = [option for option in alternatives(expression) if option <= accepted]
    if not usable:
        refused = sorted({name for option in alternatives(expression) for name in option} - accepted)
        raise Failure(f"is under {' and '.join(refused)}, which licenses.py does not accept")
    return sorted(set().union(*usable))


def normalized(text):
    lines = [line.rstrip() for line in text.replace("\r\n", "\n").replace("\r", "\n").lstrip("﻿").split("\n")]
    while lines and not lines[0]:
        lines.pop(0)
    while lines and not lines[-1]:
        lines.pop()
    return "\n".join(lines)


def read_text(path):
    return decoded(path.read_bytes(), path.name)


def decoded(data, name):
    if len(data) > TEXT_LIMIT:
        raise Failure(f"has a license file of {len(data)} bytes: {name}")
    try:
        return normalized(data.decode("utf-8"))
    except UnicodeDecodeError:
        return normalized(data.decode("latin-1"))


def license_files(folder, named=None):
    """The license and notice files at the top of a package (and in a REUSE LICENSES/ folder),
    as (name, text), sorted by name."""
    found = {}
    for entry in sorted(folder.iterdir()):
        if entry.is_dir() and entry.name.upper() == "LICENSES" and not entry.is_symlink():
            for inner in sorted(entry.iterdir()):
                if inner.is_file() and inner.suffix.lower() not in NOT_TEXT:
                    found[f"{entry.name}/{inner.name}"] = inner
        elif entry.is_file() and LICENSE_FILE.fullmatch(entry.name) and entry.suffix.lower() not in NOT_TEXT:
            found[entry.name] = entry
    if named:
        path = (folder / named).resolve()
        if path.is_file() and folder.resolve() in path.parents:
            found.setdefault(named, path)
    return [(name, read_text(path)) for name, path in sorted(found.items()) if read_text(path)]


def standard_text(name):
    path = TEXTS / f"{name}.txt"
    if not path.is_file():
        raise Failure(f"ships no license file, and license-texts/ has no standard {name} text")
    return normalized(path.read_text(encoding="utf-8"))


class Package:
    def __init__(self, kind, name, version, expression, origin, files, authors=(), accepted=ACCEPTED, linked=None):
        self.kind, self.name, self.version, self.origin = kind, name, version, origin
        self.expression, self.linked = expression, linked
        self.ids = license_ids(expression, accepted)
        self.restricted = self.ids != sorted({name for option in alternatives(expression) for name in option})
        self.files = files
        self.authors = [author for author in authors if isinstance(author, str) and author.strip()]
        self.standard = [] if files else [(name, standard_text(name)) for name in self.ids]

    @property
    def key(self):
        return (self.name.lower(), self.name, self.version)


def checked(make, label, problems):
    try:
        return make()
    except Failure as error:
        problems.append(f"{label} {error}")
    except OSError as error:
        problems.append(f"{label} could not be read: {error}")
    return None


# ---- Rust ----


def cargo(root, *arguments):
    result = subprocess.run(["cargo", *arguments], cwd=root, capture_output=True, text=True)
    if result.returncode != 0:
        raise Failure(f"cargo {' '.join(arguments[:2])} failed:\n{result.stderr.strip()}")
    return result.stdout


TREE_LINE = re.compile(r"(\S+) v(\S+)(?: \((?!proc-macro\)|\*\))([^)]*)\))?(?: \(proc-macro\))?(?: \(\*\))?")


def shipped_crates(root, builds=BUILDS):
    """(name, version, path or None) of every crate in the builds, from `cargo tree`: normal and
    build dependencies, including procedural macros, with each build's target and features."""
    found = set()
    for target, packages, flags in builds:
        selection = [argument for package in packages for argument in ("-p", package)]
        output = cargo(root, "tree", "--frozen", "--target", target, *selection, *flags,
                       "-e", "normal,build", "--prefix", "none", "-f", "{p}")
        for line in output.splitlines():
            if not line.strip():
                continue
            match = TREE_LINE.fullmatch(line.strip())
            if not match:
                raise Failure(f"cargo tree printed an unexpected line: {line!r}")
            source = match.group(3)
            found.add((match.group(1), match.group(2), source if source and source.startswith("/") else None))
    return found


def rust_packages(root, problems):
    metadata = json.loads(cargo(root, "metadata", "--format-version", "1", "--frozen"))
    members = set(metadata["workspace_members"])
    index = {}
    for package in metadata["packages"]:
        index.setdefault((package["name"], package["version"]), []).append(package)
    result = []
    for name, version, path in sorted(shipped_crates(root)):
        candidates = index.get((name, version), [])
        if path is not None:
            candidates = [item for item in candidates if Path(item["manifest_path"]).parent == Path(path)]
        if len(candidates) != 1:
            problems.append(f"crate {name} {version} is not exactly one package in cargo metadata")
            continue
        package = candidates[0]
        if package["id"] in members:
            continue
        folder = Path(package["manifest_path"]).parent
        if package["source"] is None:
            relative = folder.resolve().relative_to(root.resolve()).as_posix()
            origin = f"vendored in this repository ({relative})"
        else:
            origin = f"https://crates.io/crates/{name}/{version}"
        made = checked(lambda: Package("crate", name, version, package["license"], origin,
                                       license_files(folder, package.get("license_file")),
                                       package.get("authors") or ()),
                       f"crate {name} {version}", problems)
        if made:
            result.append(made)
    return result


class TextOnly(HTMLParser):
    """The text of the toolchain's HTML notices, one paragraph per block."""

    BLOCKS = {"p", "div", "li", "h1", "h2", "h3", "h4", "pre", "br", "tr", "ul", "section"}

    def __init__(self):
        super().__init__(convert_charrefs=True)
        self.parts, self.skip = [], 0

    def handle_starttag(self, tag, attrs):
        if tag in ("style", "script", "title"):
            self.skip += 1
        elif tag in self.BLOCKS:
            self.parts.append("\n")

    def handle_endtag(self, tag):
        if tag in ("style", "script", "title"):
            self.skip -= 1
        elif tag in self.BLOCKS:
            self.parts.append("\n")

    def handle_data(self, data):
        if not self.skip:
            self.parts.append(data)


def html_text(path):
    parser = TextOnly()
    parser.feed(path.read_text(encoding="utf-8"))
    lines = [line.strip() if not line.startswith(" ") else line.rstrip() for line in "".join(parser.parts).split("\n")]
    return normalized(re.sub(r"\n{3,}", "\n\n", "\n".join(lines)))


def toolchain(root):
    """The Rust standard library (in every program) and musl libc (in the Linux programs)."""
    sysroot = Path(subprocess.run(["rustc", "--print", "sysroot"], cwd=root, capture_output=True,
                                  text=True, check=True).stdout.strip())
    release = subprocess.run(["rustc", "--version"], cwd=root, capture_output=True, text=True,
                             check=True).stdout.split()[1]
    notices = sysroot / "share/doc/rust/COPYRIGHT-library.html"
    if not notices.is_file():
        raise Failure(f"the Rust toolchain has no {notices.name}")
    std = Package("toolchain", "Rust standard library", release, "MIT OR Apache-2.0",
                  "https://github.com/rust-lang/rust (the toolchain rust-toolchain.toml pins)",
                  [("COPYRIGHT-library.html, as text", html_text(notices))])
    try:
        environment = subprocess.run(["zig", "env"], capture_output=True, text=True, check=True).stdout
    except (OSError, subprocess.CalledProcessError) as error:
        raise Failure(f"zig is needed for musl's copyright file: {error}")
    match = re.search(r'"?lib_dir"?\s*[:=]\s*"([^"]+)"', environment)
    copyright_file = Path(match.group(1)) / "libc/musl/COPYRIGHT" if match else None
    if copyright_file is None or not copyright_file.is_file():
        raise Failure("zig's musl sources have no COPYRIGHT file")
    musl = Package("toolchain", "musl libc", "", "MIT",
                   "https://musl.libc.org/, linked into the Linux programs by the Rust toolchain's "
                   "musl targets (this COPYRIGHT file is from the musl sources Zig carries)",
                   [("COPYRIGHT", read_text(copyright_file))])
    return [std, musl]


# ---- npm ----


def resolve(start, name):
    """Node's lookup of package `name` from the folder `start`, as a real path."""
    folder = Path(start)
    for candidate in (folder, *folder.parents):
        if candidate.name == "node_modules":
            continue
        manifest = candidate / "node_modules" / name / "package.json"
        if manifest.is_file():
            return manifest.parent.resolve()
    return None


def npm_expression(manifest):
    value = manifest.get("license")
    if isinstance(value, dict):
        value = value.get("type")
    if value is None and isinstance(manifest.get("licenses"), list):
        kinds = [item.get("type") for item in manifest["licenses"] if isinstance(item, dict)]
        value = " OR ".join(kind for kind in kinds if isinstance(kind, str))
    if isinstance(value, str):
        value = value.strip()
        if value.startswith("(") and value.endswith(")") and value.count("(") == 1:
            value = value[1:-1]
    return value


def npm_packages(app, problems):
    """The packages the interface's `dependencies` pull in at run time: their dependencies,
    the optional ones that are installed, and the peers they need."""
    top = json.loads((app / "package.json").read_text(encoding="utf-8"))
    queue = [(app, name, False) for name in sorted(top.get("dependencies", {}))]
    seen, result = set(), []
    while queue:
        start, name, optional = queue.pop(0)
        folder = resolve(start, name)
        if folder is None:
            if not optional:
                problems.append(f"npm package {name} (needed from {start}) is not installed")
            continue
        if folder in seen:
            continue
        seen.add(folder)
        manifest = json.loads((folder / "package.json").read_text(encoding="utf-8"))
        version = manifest.get("version", "?")
        peers_meta = manifest.get("peerDependenciesMeta") or {}
        for dependency in sorted(manifest.get("dependencies") or {}):
            queue.append((folder, dependency, False))
        for dependency in sorted(manifest.get("optionalDependencies") or {}):
            queue.append((folder, dependency, True))
        for dependency in sorted(manifest.get("peerDependencies") or {}):
            if not (peers_meta.get(dependency) or {}).get("optional"):
                queue.append((folder, dependency, True))
        origin = f"https://www.npmjs.com/package/{name}/v/{version}"
        made = checked(lambda: Package("npm", name, version, npm_expression(manifest), origin,
                                       license_files(folder), npm_authors(manifest)),
                       f"npm package {name} {version}", problems)
        if made:
            result.append(made)
    return result


def npm_authors(manifest):
    author = manifest.get("author")
    if isinstance(author, dict):
        author = author.get("name")
    return [author] if isinstance(author, str) else []


# ---- what an account's Linux downloads ----


def codex(root):
    """Codex as THIRD-PARTY-NOTICES.md has it: scripts/codex/bump.py keeps its release and its
    NOTICE there."""
    section = re.search(r"^### OpenAI Codex\n.*?(?=^##)", read_text(root / "THIRD-PARTY-NOTICES.md"), re.S | re.M)
    release = section and re.search(r"<(https://\S+/rust-v([^>\s]+))>", section[0])
    notice = section and re.search(r"^```text\n(.*?)\n```$", section[0], re.S | re.M)
    if not release or not notice:
        raise Failure("has no release or no NOTICE in THIRD-PARTY-NOTICES.md")
    files = [("LICENSE", standard_text("Apache-2.0")), ("NOTICE", notice[1])]
    return Package("download", "OpenAI Codex", release[2], "Apache-2.0", release[1], files)


# ---- the file ----


def heading(title):
    return f"{RULE}\n{title}\n{RULE}\n"


def render(root, sections):
    """The whole file. `sections` is [(title, [Package])]. A text two or more packages carry word
    for word is printed once at the end; standard texts always are."""
    counts = {}
    for _, packages in sections:
        for package in packages:
            for _, text in package.files:
                digest = hashlib.sha256(text.encode()).hexdigest()
                counts[digest] = counts.get(digest, 0) + 1
    shared, shared_texts, numbered = {}, [], []

    def shared_label(digest, text, label=None):
        if digest not in shared:
            if label is None:
                numbered.append(digest)
                label = f"shared text {len(numbered)}"
            shared[digest] = label
            shared_texts.append((label, text))
        return shared[digest]

    own = [("LICENSE", read_text(root / "LICENSE")), ("NOTICE", read_text(root / "NOTICE"))]
    out = [
        "Third-party licenses of Claude Manager\n",
        "Claude Manager is licensed under the Apache License 2.0; its LICENSE and NOTICE come first.",
        "The programs and the interface it ships contain the software below, each under its own",
        "license. Each entry names a package, its version and its license (an SPDX expression), and",
        "gives the license and notice files the package carries, with its copyright lines. A package",
        "that carries none gets the standard text of each license it names. A text that several",
        "packages carry word for word is printed once, under \"Shared texts\" at the end.\n",
        "The first section is QEMU, which runs each account's Linux as cm-sandbox, with every library",
        "linked into it; each release's Claude-Manager-<version>-qemu-source.tar.xz holds their source.\n",
        "The other software the app includes (Xray-core, the Linux packages) ships with its own",
        "license files; THIRD-PARTY-NOTICES.md in the source repository lists it:",
        "https://github.com/zoefix/claude-manager/blob/main/THIRD-PARTY-NOTICES.md\n",
        "The last section before the shared texts is not part of the app: an account's Linux downloads",
        "it from its maker.\n",
        heading("Claude Manager"),
    ]
    for name, text in own:
        out += [f"== {name} ==\n", text, ""]
    for title, packages in sections:
        out.append(heading(f"{title} ({len(packages)})"))
        for package in sorted(packages, key=lambda item: item.key):
            out += [LINE, f"{package.name} {package.version}".strip(), f"License: {package.expression}"]
            if package.restricted:
                out.append(f"Used under: {' and '.join(package.ids)}")
            out.append(f"Source: {package.origin}")
            if package.linked:
                out.append(f"In: {package.linked}")
            out.append("")
            for name, text in package.files:
                digest = hashlib.sha256(text.encode()).hexdigest()
                if counts[digest] > 1:
                    out += [f"== {name} == the same as {shared_label(digest, text)}, below", ""]
                else:
                    out += [f"== {name} ==\n", text, ""]
            if package.standard:
                holders = ", ".join(package.authors) if package.authors else "its authors"
                out += ["The package carries no license file. Copyright: " + holders + ".", ""]
                for name, text in package.standard:
                    label = shared_label(f"standard:{name}", text, f"the standard {name} text")
                    out += [f"== {name} == {label}, below", ""]
    out.append(heading(f"Shared texts ({len(shared_texts)})"))
    for label, text in shared_texts:
        out += [LINE, label[0].upper() + label[1:], LINE, "", text, ""]
    return "\n".join(out).rstrip("\n") + "\n"


def qemu_packages(root, cache, problems):
    """QEMU and everything linked into the QEMU programs; their texts come from pinned sources."""
    try:
        found = qemu_licenses.components(root, cache)
    except (qemu_licenses.Failure, OSError, tarfile.TarError) as error:
        problems.append(f"the QEMU sources: {error}")
        return []
    accepted = ACCEPTED | qemu_licenses.ACCEPTED
    result = []
    for name, version, expression, origin, linked, files in found:
        texts = [(file, decoded(data, file)) for file, data in files]
        made = checked(lambda: Package("qemu", name, version, expression, origin, texts, accepted=accepted,
                                       linked=linked), f"{name} {version}", problems)
        if made:
            result.append(made)
    return result


def generate(root, output, qemu_cache):
    problems = []
    qemu = qemu_packages(root, qemu_cache, problems)
    rust = rust_packages(root, problems)
    npm = npm_packages(root / "apps/desktop", problems)
    tools = checked(lambda: toolchain(root), "the Rust toolchain", problems) or []
    downloaded = checked(lambda: [codex(root)], "OpenAI Codex", problems) or []
    if problems:
        raise Failure("cannot list every license:\n  " + "\n  ".join(problems))
    text = render(root, [("QEMU and what is linked into it", qemu), ("Rust toolchain", tools),
                         ("Rust crates", rust), ("npm packages", npm),
                         ("Downloaded by an account's Linux, not part of the app", downloaded)])
    temporary = output.with_name(f".{output.name}.tmp")
    temporary.write_text(text, encoding="utf-8")
    os.replace(temporary, output)
    print(f"{output}: {len(qemu)} QEMU components, {len(rust)} Rust crates, {len(npm)} npm packages, "
          f"{len(text.encode())} bytes")


def main(arguments):
    parser = argparse.ArgumentParser(prog="licenses.py")
    commands = parser.add_subparsers(dest="command", required=True)
    make = commands.add_parser("generate", help=f"write {FILE_NAME}")
    make.add_argument("--root", type=Path, default=ROOT)
    make.add_argument("--output", type=Path)
    make.add_argument("--qemu-cache", type=Path, help="qemu_source.py's cache (default: <root>/target/qemu-source)")
    options = parser.parse_args(arguments)
    try:
        generate(options.root, options.output or options.root / "target" / FILE_NAME,
                 options.qemu_cache or options.root / "target/qemu-source")
    except Failure as error:
        print(f"licenses.py: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
