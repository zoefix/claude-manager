"""Which of the names in `protocol.json` this app uses, what of them a release has otherwise, and by
which words of Codex's it knows an answer.

Nobody keeps a list. A method counts when a source names it. From there on a field, kind or value
counts when a source has the word, in the spelling of the protocol or as the Rust name that serde
spells that way, and it leads on to the type it holds. That is rather too much than too little,
which costs nothing: only names that a release lacks are ever looked at."""

import re

import protocol

PLACES = ("crates/*/src", "apps/desktop/guest")
SUFFIXES = ("", ".py", ".rs", ".sh")
IS_TEST = re.compile(r"(^|[/_])(tests?|testing|fake|fixtures)([/_.]|$)")
IS_CODEX = re.compile(r"(^|/)codex")
# Settings have everyday names, so only the sources that write them count.
IS_SETTINGS = re.compile(r"settings|/mcp/")

RUST = re.compile(
    r"""//[^\n]*|/\*.*?\*/
    |r(?P<fence>\#*)"(?P<raw>.*?)"(?P=fence)
    |"(?P<text>(?:[^"\\]|\\.)*)"
    |'(?:[^'\\\n]|\\.)'
    |(?P<name>[A-Za-z_]\w*)""",
    re.S | re.X,
)
PYTHON = re.compile(
    r"""\#[^\n]*|\"\"\".*?\"\"\"
    |"(?P<text>(?:[^"\\\n]|\\.)*)"
    |'(?P<raw>(?:[^'\\\n]|\\.)*)'
    |(?P<name>[A-Za-z_]\w*)""",
    re.S | re.X,
)
# They stand at the end of a file.
TESTS = re.compile(r"^#\[cfg\((?:all\()?test\b.*\]\n(?:#\[.*\]\n)*mod \w+ \{", re.M)
WORD = re.compile(r"[A-Za-z_][\w/-]*")
OPTION = re.compile(r"--[a-z][\w-]*")


def _spellings(name):
    """What serde may make of a Rust name: `turn_id` and `InProgress` are `turnId` and
    `inProgress`, or `in_progress` and `in-progress` for some types."""
    if name.isupper():
        return {name}
    if not name[:1].isupper():
        first, *rest = name.split("_")
        return {name, first + "".join(part[:1].upper() + part[1:] for part in rest)}
    snake = re.sub(r"(?<!^)(?=[A-Z])", "_", name).lower()
    return {name, name[:1].lower() + name[1:], snake, snake.replace("_", "-")}


def words(text, suffix):
    """Every word of a source that can be one of Codex's; what comments say does not count."""
    is_python = suffix == ".py" or text.startswith("#!/usr/bin/python3")
    if suffix != ".rs" and not is_python:
        text = "\n".join(line for line in text.splitlines() if not line.lstrip().startswith("#"))
        return set(WORD.findall(text)) | set(OPTION.findall(text))
    if suffix == ".rs":
        text = TESTS.split(text, maxsplit=1)[0]
    found = set()
    for token in (PYTHON if is_python else RUST).finditer(text):
        for name in [token["name"]] if token["name"] else WORD.findall(token["raw"] or ""):
            found |= _spellings(name)
        said = token["raw"] or token["text"] or ""
        found |= set(OPTION.findall(said))
        # `/turn/id` leads to a field inside another.
        found |= set(said.split("/") if said.startswith("/") else [said])
    return found - {""}


def sources(repo, methods):
    """`{path: its words}` of whatever speaks with Codex: the files named after it, and those that
    name one of its methods."""
    spoken = [f'"{method}"' for method in methods if "/" in method]
    found = {}
    for place in PLACES:
        for folder in sorted(repo.glob(place)):
            for path in sorted(folder.rglob("*")):
                name = path.relative_to(repo).as_posix()
                if path.suffix not in SUFFIXES or IS_TEST.search(name) or not path.is_file():
                    continue
                text = path.read_text(encoding="utf-8")
                if IS_CODEX.search(name) or any(method in text for method in spoken):
                    found[name] = words(text, path.suffix)
    return found


def sentences(found):
    """`{words: the files that have them}` for what the app may know an answer of Codex's by. Most
    are the app's own words, which no release says. A part that is only put in when it is said
    (`{id}`), a quote or a line's end divides them."""
    said = {}
    for path, its in found.items():
        for text in its:
            for one in re.split(r"\\.|[{}'\"`]", text):
                if len(one.strip()) >= 8 and one.isascii() and re.search(r"[^\w/.-]", one.strip()):
                    said.setdefault(one, []).append(path)
    return said


def _last(name):
    """The word of a name that a source would have."""
    return re.split(r"[.=) ]", name)[-1]


def _followed(facts, roots, said):
    """The names among `facts` that the types in `roots` lead to by words that are said."""
    by_type = {}
    for name in facts:
        by_type.setdefault(re.match(r"\w+", name)[0], []).append(name)
    waiting = [one for root in roots for one in re.findall(r"\w+", root)]
    seen, found = set(), []
    while waiting:
        one = waiting.pop()
        if one in seen or one not in by_type:
            continue
        seen.add(one)
        for name in by_type[one]:
            if "|" in name:
                waiting.append(name.partition("|")[2].strip("[]{}"))
                continue
            kinds = [kind for kind in re.findall(r"\(([^()]*)\)", name) if "+" not in kind]
            if name == one or all(word in said for word in [*kinds, _last(name)]):
                found.append(name)
                waiting += re.findall(r"\w+", facts[name])
    return found


def _everything(found):
    return set().union(*found.values())


def used(record, found):
    """`{(group, name): the files that have its word}`; `found` is what `sources` gave."""
    said = _everything(found)
    writing = {path: its for path, its in found.items() if IS_SETTINGS.search(path)}
    set_by_us = _everything(writing)
    named = [name for name in record["methods"] if name in said]
    roots = [record["methods"][name].partition(": ")[2] for name in named]
    # The settings nobody overrules have a file of their own; the protocol only has their names
    # in what reads them back.
    names = {
        "methods": named,
        "types": _followed(record["types"], roots, said)
        + _followed(record["types"], ["ConfigRequirements"], set_by_us),
        "settings": _followed(record["settings"], ["config"], set_by_us),
        "commands": [name for name in record["commands"] if _last(name) in said],
        "features": [name for name in record["features"] if name in set_by_us],
    }
    return {
        (group, name): sorted(
            path
            for path, its in (writing if group in ("settings", "features") else found).items()
            if _last(name) in its
        )
        for group in names
        for name in names[group]
    }


def touched(record, found):
    """The names around those the app uses: every one of a type it reads or writes, and all
    methods, commands and features."""
    types = {
        (group, re.match(r"\w+", name)[0]) for group, name in used(record, found) if group in ("types", "settings")}
    return {
        (group, name)
        for group, name in protocol.names(record)
        if group not in ("types", "settings") or (group, re.match(r"\w+", name)[0]) in types
    }


def _filled(record, found):
    """The names of the types this app fills in: with its questions, and as its answers."""
    said = _everything(found)
    roots = []
    for name in sorted(said & record["methods"].keys()):
        speaker, _, what = record["methods"][name].partition(": ")
        question, _, answer = what.partition(" -> ")
        roots.append(question if speaker.endswith("by us") else answer)
    return _followed(record["types"], roots, said)


def otherwise(ours, theirs, found):
    """What the app uses of `ours` and `theirs` does not have like that, and what `theirs` cannot
    do without and the app does not say: `{name: (ours, theirs, the files that have its word)}`."""
    apart = protocol.differences(ours, theirs)
    lost = {
        name: (*apart[group, name], files)
        for (group, name), files in used(ours, found).items()
        if (group, name) in apart
    }
    filled = {re.match(r"\w+", name)[0] for name in _filled(ours, found)}
    needed = {
        name: (None, now, [])
        for (group, name), (was, now) in apart.items()
        if group == "types" and was is None and not re.search(r"[=|]|\?$", name + now)
        and "." in name and re.match(r"\w+", name)[0] in filled
    }
    return {**lost, **needed}
