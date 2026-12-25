"""OpenAI's release page, the packages on it, and what the program in them says of itself.

Nothing of a package is believed before its checksum is the one the page gives, and the program
only ever runs in the box."""

from collections import namedtuple
from concurrent.futures import ThreadPoolExecutor
import datetime
import hashlib
import json
import os
from pathlib import Path
import platform
import re
import shutil
import subprocess
import tarfile
import tempfile
import time
import urllib.error
import urllib.request

import box

REPO = Path(__file__).resolve().parent.parent.parent
RELEASES = "https://api.github.com/repos/openai/codex/releases"
DOWNLOADS = "https://github.com/openai/codex/releases/download/rust-v"
SOURCES = "https://raw.githubusercontent.com/openai/codex/rust-v"
USER_AGENT = "claude-manager-dev"
MACHINES = ("aarch64", "x86_64")
KINDS = {"tar.zst": "zstd", "tar.gz": "gzip"}
# One connection is slow, and some stand still: small pieces, many at once.
PIECE = 4_000_000
AT_ONCE = 16
TRIES = 8
ANSWER_LIMIT = 16_000_000
DESCRIPTION = "codex-package.json"

Release = namedtuple("Release", "version published packages")
Newest = namedtuple("Newest", "version published")


class Package(namedtuple("Package", "machine kind bytes sha256")):
    @property
    def name(self):
        return f"codex-package-{self.machine}-unknown-linux-musl.{self.kind}"


def _get(url, limit=ANSWER_LIMIT, timeout=60, **headers):
    request = urllib.request.Request(url, headers={"User-Agent": USER_AGENT, **headers})
    with urllib.request.urlopen(request, timeout=timeout) as response:
        if not response.geturl().startswith(url.partition("://")[0] + "://"):
            raise SystemExit(f"{url} leads to another kind of address")
        data = response.read(limit + 1)
    if len(data) > limit:
        raise SystemExit(f"{url} says more than it should")
    return response.status, data


def _page(way, **options):
    data = json.loads(_get(f"{RELEASES}/{way}", **options)[1])
    published = datetime.datetime.fromisoformat(data["published_at"].replace("Z", "+00:00"))
    return data, published


def newest(**options):
    """The newest release that is not a preview."""
    data, published = _page("latest", **options)
    return Newest(data["tag_name"].removeprefix("rust-v"), published)


def published(version, **options):
    return _page(f"tags/rust-v{version}", **options)[1]


def look_up(version):
    """The packages of a release with the sizes and checksums its page gives. The list of
    checksums beside them only has one of the two compressions, and has to agree."""
    data, moment = _page(f"tags/rust-v{version}")
    assets = {asset["name"]: asset for asset in data["assets"]}
    listed = _get(f"{DOWNLOADS}{version}/codex-package_SHA256SUMS")[1].decode().splitlines()
    sums = {name: sum_ for sum_, name in (line.split() for line in listed if line.strip())}
    packages = []
    for machine in MACHINES:
        for kind in KINDS:
            package = Package(machine, kind, 0, "")
            asset = assets.get(package.name)
            digest = re.fullmatch("sha256:([0-9a-f]{64})", (asset or {}).get("digest") or "")
            if not digest:
                raise SystemExit(f"the page of Codex {version} has no {package.name} with a SHA-256")
            package = package._replace(bytes=asset["size"], sha256=digest[1])
            if sums.get(package.name, package.sha256) != package.sha256:
                raise SystemExit(f"the page of Codex {version} gives two checksums for {package.name}")
            packages.append(package)
    if not any(package.name in sums for package in packages):
        raise SystemExit(f"the list of checksums of Codex {version} has none of its packages")
    return Release(version, moment, packages)


def address(version, package):
    return f"{DOWNLOADS}{version}/{package.name}"


def settings(version):
    """The schema of `config.toml`."""
    return json.loads(_get(f"{DOWNLOADS}{version}/config-schema.json")[1])


def notice(version):
    """What Codex's license asks to be passed on."""
    return _get(f"{SOURCES}{version}/NOTICE")[1].decode()


def digest_of(path):
    value = hashlib.sha256()
    with path.open("rb") as file:
        for data in iter(lambda: file.read(1024 * 1024), b""):
            value.update(data)
    return value.hexdigest()


def _piece(url, start, size):
    for attempt in range(TRIES):
        if attempt:
            time.sleep(2)
        try:
            status, data = _get(url, size, timeout=30, Range=f"bytes={start}-{start + size - 1}")
        except OSError as error:
            if isinstance(error, urllib.error.HTTPError):
                error.close()
            reason = error
            continue
        if status == 206 and len(data) == size:
            return data
        reason = f"it answers {status} with {len(data)} bytes"
    raise SystemExit(f"{url} does not come: {reason}")


def download(package, url, cache):
    """The package in `cache`, which keeps it for the next time."""
    target = cache / package.name
    if target.is_file() and target.stat().st_size == package.bytes and digest_of(target) == package.sha256:
        return target
    cache.mkdir(parents=True, exist_ok=True)
    partial = cache / f"{package.name}.partial"
    with partial.open("wb") as file, ThreadPoolExecutor(AT_ONCE) as pool:
        file.truncate(package.bytes)
        starts = range(0, package.bytes, PIECE)
        sizes = [min(PIECE, package.bytes - start) for start in starts]
        for start, data in zip(starts, pool.map(lambda one: _piece(url, *one), zip(starts, sizes))):
            file.seek(start)
            file.write(data)
    if digest_of(partial) != package.sha256:
        partial.unlink()
        raise SystemExit(f"{package.name} is not the one its page describes: the SHA-256 differs")
    partial.replace(target)
    return target


def contents(archive):
    """`{path: what it is}` of a package: of a file whether it can be run, its size and SHA-256,
    of a link where it leads. And what the package says of itself."""
    kind = next(kind for kind in KINDS if archive.name.endswith(kind))
    found, description = {}, {}
    with subprocess.Popen([KINDS[kind], "-dc", str(archive)], stdout=subprocess.PIPE) as unpacker:
        with tarfile.open(fileobj=unpacker.stdout, mode="r|") as tar:
            for member in tar:
                name = member.name.removeprefix("./")
                if member.isfile():
                    value = hashlib.sha256()
                    source = tar.extractfile(member)
                    for data in iter(lambda: source.read(1024 * 1024), b""):
                        value.update(data)
                        if name == DESCRIPTION:
                            description = json.loads(data)
                    found[name] = (bool(member.mode & 0o100), member.size, value.hexdigest())
                elif not member.isdir():
                    found[name] = (member.linkname,)
        unpacker.stdout.read()
    if unpacker.returncode:
        raise SystemExit(f"{archive.name} cannot be unpacked")
    return found, description


def check(version, machine, archives):
    """That the packages of a machine, one for each compression, hold the same, and that it is what
    the app's scripts expect. Says how much the files are together."""
    (found, description), *others = [contents(archive) for archive in archives]
    if any(other != (found, description) for other in others):
        raise SystemExit(f"the packages of Codex {version} for {machine} do not hold the same")
    is_program = found.get("bin/codex", (False,))[0] is True
    said = (description.get("version"), description.get("target"))
    if not is_program or said != (version, f"{machine}-unknown-linux-musl"):
        raise SystemExit(f"the package of Codex {version} for {machine} is made in another way: {description}")
    return sum(what[1] for what in found.values() if len(what) == 3)


def unpack(archive, place):
    """The package as a folder of its own, which only has its name once all of it is there."""
    began = place.with_name(f"{place.name}.partial")
    for old in (began, place):
        if old.exists():
            shutil.rmtree(old)
    began.mkdir(parents=True)
    kind = next(kind for kind in KINDS if archive.name.endswith(kind))
    with subprocess.Popen([KINDS[kind], "-dc", str(archive)], stdout=subprocess.PIPE) as unpacker:
        subprocess.run(["tar", "-xf", "-", "-C", str(began), "--no-same-owner"], stdin=unpacker.stdout, check=True)
    began.rename(place)
    return place


def default_cache():
    target = os.environ.get("CARGO_TARGET_DIR")
    return (Path(target) if target else REPO / "target") / "codex"


def place_of(version, cache):
    """The unpacked package for this machine, downloaded unless it is there already."""
    place = cache / version / "unpacked"
    if place.exists():
        return place
    package = next(one for one in look_up(version).packages if one.machine == platform.machine())
    return unpack(download(package, address(version, package), cache / version), place)


class Program:
    """The official program of an unpacked package."""

    def __init__(self, place):
        self.place = place

    def says(self, sentences):
        """Those of `sentences` that are somewhere in the program, in capitals or not."""
        data = Path(self.place, "bin/codex").read_bytes()
        said = b"\n".join(re.findall(rb"[ -~]{8,}", data)).lower()
        return {one for one in sentences if one.lower().encode() in said}

    def _run(self, *arguments, wrote=None):
        """What it prints, or what is in the file it `wrote` below its home."""
        with tempfile.TemporaryDirectory() as home:
            Path(home, ".codex").mkdir()
            done = box.run(self.place, home, "codex", *arguments)
            if done.returncode:
                raise SystemExit(f"codex {' '.join(arguments)} ends with {done.returncode}:\n{done.stderr[-2000:]}")
            return Path(home, wrote).read_text(encoding="utf-8") if wrote else done.stdout

    def version(self):
        return self._run("--version").split()[-1]

    def helps(self):
        return {"codex": self._run("--help"), "codex app-server": self._run("app-server", "--help")}

    def features(self):
        return self._run("features", "list")

    def schema(self):
        """The whole protocol, with what is still being tried out: the app uses some of that."""
        wrote = "schema/codex_app_server_protocol.schemas.json"
        words = ("app-server", "generate-json-schema", "--experimental", "--out", f"{box.HOME}/schema")
        return json.loads(self._run(*words, wrote=wrote))
