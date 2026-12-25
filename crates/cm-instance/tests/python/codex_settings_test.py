"""Tests which of the account's MCP servers go into Codex's settings for the whole machine.

Run: python3 -I codex_settings_test.py <settings.py>
"""

import io
import json
import os
import runpy
import subprocess
import sys
import tempfile
import time
import tomllib
import unittest

PROGRAM = sys.argv.pop(1)
HOME = "/home/zoe's [own] *"
PROJECT = "/work/a [b] *"
CHROME = '\n[mcp_servers.chrome]\nargs = ["connect", "user:chrome"]\ncommand = "/usr/local/libexec/cm/cm-mcp"\n'
WEB = '\n[mcp_servers.web]\nurl = "http://127.0.0.1:41000/mcp"\n'
OURS = {"chrome": CHROME, "web": WEB}
TAKES_CHROME = '[mcp_servers.chrome]\ncommand = "chrome"\n'
TRUST = f'[projects."{PROJECT}"]\ntrust_level = "trusted"\n'
STDIO = {"args", "cwd", "env", "env_vars"}
HTTP = {"auth", "bearer_token_env_var", "env_http_headers", "http_headers", "http_headers_helper", "oauth", "oauth_resource"}
# Reading from a share that does not answer. How long that takes, nobody can tell; here it is long
# enough to see who waits for it.
SILENCE = """
import os, time
opened = os.open
def slowly(path, *rest, **more):
    if "/silent/" in os.path.realpath(path):
        time.sleep(8)
    return opened(path, *rest, **more)
os.open = slowly
"""


def together(lower, upper):
    """Two layers the way Codex puts them together: tables key by key."""
    if not (isinstance(lower, dict) and isinstance(upper, dict)):
        return upper
    return {**lower, **{key: together(lower.get(key), value) for key, value in upper.items()}}


class Settings(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = os.path.join(folder.name, "root")
        self.own = self.place(f"{HOME}/.codex/config.toml")
        self.project = self.place(f"{PROJECT}/.codex/config.toml")

    def place(self, path):
        path = self.root + path
        os.makedirs(os.path.dirname(path), exist_ok=True)
        return path

    def write(self, path, content):
        with open(path, "wb") as file:
            file.write(content if isinstance(content, bytes) else content.encode())

    def say(self, own="", project=None):
        """Their settings; with `project` also those of one they trust."""
        self.write(self.own, own + (TRUST if project is not None else ""))
        self.write(self.project, project or "")

    def run_it(self, ours=None, program=(PROGRAM,), opened=()):
        said = json.dumps(OURS if ours is None else ours) if ours != b"" else ""
        lately = self.place("/run/lately")
        self.write(lately, "".join(f"{folder}\n" for folder in opened))
        command = [sys.executable, "-IS", *program, self.root, HOME, lately]
        # `codex-settings` has this open for it.
        waiting = os.path.join(self.root, "waiting")
        within = ["/bin/sh", "-c", 'exec "$@" 8>"$0"', waiting, *command]
        return subprocess.run(within, input=said.encode(), capture_output=True, timeout=30)

    def print(self, ours=None, opened=()):
        done = self.run_it(ours, opened=opened)
        self.assertEqual((done.returncode, done.stderr), (0, b""))
        return done.stdout.decode()

    def ask(self, ours=None):
        """What it prints, once it is certain that Codex can read that together with theirs."""
        text = self.print(ours)
        whole = tomllib.loads(text)
        for path in filter(os.path.isfile, (self.own, self.project)):
            with open(path, "rb") as file:
                whole = together(whole, tomllib.load(file))
            for name, server in whole.get("mcp_servers", {}).items():
                ways = {"command", "url"} & server.keys()
                self.assertEqual(len(ways), 1, (path, name, server))
                self.assertFalse(server.keys() & (HTTP if "command" in ways else STDIO), (path, name, server))
        return text

    def opens_in(self, *folders):
        """What it prints once conversations were about to open there."""
        return self.print(opened=folders)

    def servers(self, text):
        return tomllib.loads(text).get("mcp_servers", {})

    def test_without_settings_of_theirs_all_of_ours_are_there(self):
        self.assertEqual(self.ask(), CHROME + WEB)
        self.assertEqual(self.ask({}), "")
        self.assertEqual(self.ask(b""), "")

    def test_a_name_they_gave_a_way_to_is_theirs(self):
        for theirs in ('command = "chrome"', 'url = "https://mcp.example.com/mcp"'):
            with self.subTest(theirs=theirs):
                self.say(f"[mcp_servers.chrome]\n{theirs}\n")
                self.assertEqual(self.ask(), WEB)
                self.say(project=f"[mcp_servers.chrome]\n{theirs}\n")
                self.assertEqual(self.ask(), WEB)

    def test_one_they_only_say_more_of_stays_ours(self):
        self.say("[mcp_servers]\nchrome = { enabled = false }\nweb.startup_timeout_sec = 60\n")
        self.assertEqual(self.ask(), CHROME + WEB)

    def test_one_they_turned_off_that_is_gone_has_something_in_its_place(self):
        self.say("[mcp_servers.chrome]\nenabled = false\n", "[mcp_servers.web]\nstartup_timeout_sec = 60\n")
        self.assertEqual(
            self.servers(self.ask({})),
            {name: {"command": "true", "enabled": False} for name in ("chrome", "web")},
        )

    def test_what_goes_with_the_other_way_alone_leaves_no_room_for_ours(self):
        # Both were the other way round when they wrote this.
        self.say('[mcp_servers.web]\nenv = { A = "1" }\n[mcp_servers.chrome.http_headers]\nX-A = "1"\n')
        nowhere = {"url": "http://127.0.0.1:9/", "enabled": False}
        self.assertEqual(self.servers(self.ask()), {"web": {"command": "true", "enabled": False}, "chrome": nowhere})

    def test_turned_off_everywhere_but_given_by_a_project(self):
        self.say("[mcp_servers.chrome]\nenabled = false\n", '[mcp_servers.chrome]\nurl = "https://mcp.example.com/mcp"\n')
        # Whether it is on is for their files alone to say.
        self.assertEqual(self.servers(self.ask({"chrome": CHROME})), {"chrome": {"url": "http://127.0.0.1:9/"}})

    def test_a_project_that_says_more_of_one_of_their_own(self):
        self.say(TAKES_CHROME, "[mcp_servers.chrome]\nenabled = false\n")
        self.assertEqual(self.ask(), WEB)

    def test_only_projects_they_trust_have_a_say(self):
        self.write(self.project, TAKES_CHROME)
        for own in ("", TRUST.replace("trusted", "untrusted"), TRUST.replace("/work", "work")):
            with self.subTest(own=own):
                self.write(self.own, own)
                self.assertEqual(self.print(), CHROME + WEB)

    def test_a_folder_opened_for_the_first_time_counts_already(self):
        self.write(self.project, TAKES_CHROME)
        for own in ("", TRUST.replace("trusted", "untrusted")):
            with self.subTest(own=own):
                self.write(self.own, own)
                self.assertEqual(self.opens_in(PROJECT), WEB)
                self.assertEqual(self.opens_in(f"{PROJECT}/../{os.path.basename(PROJECT)}/"), WEB)
                # Without a repository the ones above do not count.
                self.assertEqual(self.opens_in(f"{PROJECT}/src"), CHROME + WEB)
                self.assertEqual(self.opens_in("/work"), CHROME + WEB)

    def test_a_folder_within_a_project_counts_up_to_the_repository(self):
        self.say(project="")
        self.write(self.place(f"{PROJECT}/.git/HEAD"), "")
        self.write(self.place(f"{PROJECT}/api/.codex/config.toml"), TAKES_CHROME)
        for folder in (f"{PROJECT}/api", f"{PROJECT}/api/src/a"):
            self.assertEqual(self.opens_in(folder), WEB)
        self.assertEqual(self.opens_in(PROJECT), CHROME + WEB)
        # Nor what this computer's own Codex has where all of the home folder is shared.
        self.write(self.place("/work/.codex/config.toml"), "[mcp_servers.web]\ncommand = 'web'\n")
        self.assertEqual(self.opens_in(f"{PROJECT}/api"), WEB)
        self.assertEqual(self.opens_in("/work"), CHROME)
        # What Codex puts there while a command runs is no repository.
        os.unlink(self.root + f"{PROJECT}/.git/HEAD")
        self.write(self.place("/work/.git/HEAD"), "")
        self.assertEqual(self.opens_in(f"{PROJECT}/api"), "")

    def test_a_second_worktree_counts_though_only_its_branch_has_them(self):
        self.say(project="")
        self.write(self.place(f"{PROJECT}/.git/HEAD"), "")
        self.write(self.place("/work/side/.git"), f"gitdir: {PROJECT}/.git/worktrees/side\n")
        self.write(self.place("/work/side/.codex/config.toml"), TAKES_CHROME)
        for folder in ("/work/side", "/work/side/src"):
            self.assertEqual(self.opens_in(folder), WEB)
        self.assertEqual(self.opens_in(PROJECT), CHROME + WEB)
        self.assertEqual(self.opens_in(PROJECT, "/work/gone", "", "no path", "/work/side"), WEB)

    def test_their_profiles_have_one(self):
        self.write(self.place(f"{HOME}/.codex/work.config.toml"), '[mcp_servers.web]\ncommand = "web"\n' + TRUST)
        self.write(self.project, TAKES_CHROME)
        self.assertEqual(self.ask(), "")

    def test_a_share_that_does_not_answer_holds_nobody_up(self):
        self.write(self.own, TRUST + TRUST.replace(PROJECT, "/silent/app"))
        self.write(self.project, TAKES_CHROME)
        with open(PROGRAM, encoding="utf-8") as file:
            text = SILENCE + file.read()
        # As if each of them were a mount.
        within = "groups.items()"
        self.assertIn(within, text)
        apart = "[(path, [path]) for group in groups.values() for path in group]"
        program = ("-c", text.replace(within, apart))
        times = []
        for _ in range(2):
            since = time.monotonic()
            done = self.run_it(program=program)
            times.append(time.monotonic() - since)
            self.assertEqual((done.returncode, done.stdout.decode(), done.stderr), (0, WEB, b""))
        self.assertLess(times[0], 7)
        # Somebody waits there already: the next one does not wait as well.
        self.assertLess(times[1], times[0])

    def test_their_own_settings_that_do_not_answer_are_no_empty_ones(self):
        self.write(self.place("/silent/config.toml"), "")
        os.symlink(f"{self.root}/silent/config.toml", self.own)
        with open(PROGRAM, encoding="utf-8") as file:
            done = self.run_it(program=("-c", SILENCE + file.read()))
        self.assertEqual((done.returncode, done.stdout), (1, b""))

    def test_projects_are_asked_mount_by_mount(self):
        there = runpy.run_path(PROGRAM)
        table = b"""22 1 0:1 / / rw - ext4 /dev/root rw
23 22 0:2 / /mnt/cm-host rw - fuse.sshfs cm rw
24 23 0:3 / /mnt/cm-host/c/Users/me/a\\040b\\134 rw - fuse.sshfs cm rw
"""
        there["by_mount"].__globals__.update(root="", open=lambda *_: io.BytesIO(table))
        shared = "/mnt/cm-host/c/Users/me/a b\\"
        projects = ["/mnt/cm-hosts", "/work/app", "/mnt/cm-host/c", shared, f"{shared}/app"]
        self.assertEqual(
            there["by_mount"](projects),
            {"": ["/mnt/cm-hosts", "/work/app"], "/mnt/cm-host": ["/mnt/cm-host/c"], shared: [shared, f"{shared}/app"]},
        )

    def test_names_stay_within_their_line(self):
        names = ("a.b c", "笔记🗒", 'x"]\n[features]\nhooks = false #', "\x7f\x1b\\u0041", "")
        said = "\n".join(f"{json.dumps(name, ensure_ascii=False)} = {{ enabled = false }}" for name in names)
        self.say("[mcp_servers]\n" + said.replace("\x7f", "\\u007f"))
        text = self.ask({})
        self.assertEqual(list(tomllib.loads(text)), ["mcp_servers"])
        self.assertEqual(set(self.servers(text)), set(names))

    def test_what_only_codex_can_read_counts_too(self):
        for theirs in (
            "\ufeff" + TAKES_CHROME,
            "\ufeff" + TAKES_CHROME.replace("\n", "\r\n"),
            TAKES_CHROME + 'env = {\n  A = "1", # one\n\n  B = [\n    "2", # two\n  ],\n}\n',
            TAKES_CHROME + 'env = {\r\n  A = "1",\r\n}\r\n',
            TAKES_CHROME + r'args = ["a", { b = "}", }, "\e[0m\\e", "\x41\\x"]' + "\n",
            'mcp_servers = { chrome = { command = "chrome", }, }\n',
            "at = 07:32\n" + TAKES_CHROME + "since = 1979-05-27 07:32\nuntil = [1979-05-27T07:32-07:00, 07:32:01]\n",
        ):
            with self.subTest(theirs=theirs):
                self.assertRaises(ValueError, tomllib.loads, theirs)
                self.write(self.own, theirs)
                self.assertEqual(self.print(), WEB)

    def test_what_python_can_read_stays_the_same(self):
        plainer = runpy.run_path(PROGRAM)["plainer"]
        for text in (
            r'''a = "x # { \" \\"''' + "\n" + r"""b = 'C:\e\x41' # { " """ + "\n",
            'a = """\n"" { \\""" \\\n  # , }\n"""""\n' + "b = '''{ '' \\e , }'''''\n",
            "[[a.b]]\nc = [ [], [{}, { d = 1 }], # ]\n  2, ]\n[[a.b]]\n",
            'a = 07:32:00.5\nb = 1979-05-27T07:32:00+08:00\nc = 1979-05-27\n"07:32" = \'07:32\'\n',
            "a.b.\"c d\" = 1e3\r\n[\"x]\"]\r\ny = '''\r\nz'''\r\n",
        ):
            with self.subTest(text=text):
                self.assertEqual(tomllib.loads(plainer(text)), tomllib.loads(text))
        for odd in ("", '"', '"""', "'''", "}", "]]", "{ , }", "a = {", "\\", '"\\'):
            self.assertIsInstance(plainer(odd), str)

    def test_what_cannot_be_read_says_nothing(self):
        no_text, too_long = TAKES_CHROME.encode() + b"\xff", TAKES_CHROME + "#" * (1024 * 1024)
        odd = "[mcp_servers]\nchrome = 7\n", "mcp_servers = 7\n", "projects = [7]\n"
        for content in (TAKES_CHROME + "[", no_text, too_long, *odd):
            with self.subTest(content=content[:60]):
                self.write(self.own, content)
                self.assertEqual(self.print(), CHROME + WEB)
        for put in (os.mkfifo, os.mkdir, lambda path: os.symlink("gone", path)):
            with self.subTest(put=put):
                (os.rmdir if os.path.isdir(self.own) else os.unlink)(self.own)
                put(self.own)
                self.assertEqual(self.print(), CHROME + WEB)

    def test_a_link_to_their_settings_counts_and_nothing_of_theirs_changes(self):
        elsewhere = self.place("/home/dotfiles/codex.toml")
        self.write(elsewhere, TAKES_CHROME)
        os.symlink(elsewhere, self.own)
        before = os.stat(elsewhere)
        self.assertEqual(self.ask(), WEB)
        after = os.stat(elsewhere)
        self.assertEqual((after.st_ino, after.st_mtime_ns, after.st_size), (before.st_ino, before.st_mtime_ns, before.st_size))
        self.assertTrue(os.path.islink(self.own))


if __name__ == "__main__":
    unittest.main()
