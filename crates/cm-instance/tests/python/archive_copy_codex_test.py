"""What of Codex a copy of an account takes along."""

import hashlib
import importlib.util
import json
import os
from pathlib import Path
import shutil
import tempfile
import unittest


SCRIPT = Path(__file__).resolve().parents[2] / "assets/cm-archive-copy.py"
SPEC = importlib.util.spec_from_file_location("archive_copy", SCRIPT)
MODULE = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(MODULE)

USER = "/Users/example"
HOME = "Users/example/.codex"
ID = "0f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b"
ROLLOUT = "rollout-2026-12-24T16-52-02-" + ID + ".jsonl"
# Words that are in no file of a copy.
SIGN_IN, NUMBER = b"made-up-sign-in", b"11111111-2222-4333-8444-555555555555"
WORDS, OLD_COMPUTER = b"made-up-words", b"203.0.113.7:4711/made-up-key"
TOKENS = {"auth_mode": "chatgpt", "OPENAI_API_KEY": None, "last_refresh": "2026-12-24T00:00:00Z",
          "tokens": {"id_token": "x", "access_token": "x", "refresh_token": SIGN_IN.decode()}}
AUTH = json.dumps(TOKENS).encode()
NOTE = b"# Written by Claude Manager at every start; changes are overwritten.\n"

# What the person wrote.
THEIRS = {
    "config.toml": b'model = "gpt-5.5"  # mine\r\n[mcp_servers.notes]\ncommand = "notes"\n',
    "AGENTS.md": "一句话就好。\n".encode(),
    "rules/default.rules": b'prefix_rule(pattern=["git", "status"], decision="allow")\n',
    "skills/mine/SKILL.md": b"---\nname: mine\n---\n",
    "skills/mine/scripts/run.sh": b"#!/bin/sh\n",
    "prompts/mine.md": b"Look at $1.\n",
    "AGENTS.override.md": b"Answer in one line.\n",
    "work.config.toml": b'model = "gpt-5.5"\n', "Night-shift_2.config.toml": b"",
    "hooks.json": b'{"hooks": {}}\n',
    "agents/reviewer.toml": b'name = "reviewer"\n',
    "themes/mine.tmTheme": b"<plist/>\n",
    "environments.toml": b"[environments]\n",
}
# What Codex 0.180.0 left in its folder after a sign-in, some conversations, one of them archived,
# and a worktree.
CODEXS = {
    "auth.json": AUTH, "auth.json.lock": b"", "auth.lock": b"", ".credentials.json": SIGN_IN,
    "gateway_oauth.json": SIGN_IN, "secrets/local.age": SIGN_IN, "mcp-oauth-locks/file-store.lock": b"",
    "installation_id": NUMBER,
    "sessions/2026/12/24/" + ROLLOUT: WORDS, "archived_sessions/" + ROLLOUT: WORDS,
    "session_index.jsonl": WORDS, "session_index.jsonl.lock": b"", "history.jsonl": WORDS,
    "attachments/" + ID + "/picture.png": WORDS, "generated_images/one.png": WORDS,
    "memories/raw_memories.md": WORDS, "shell_snapshots/" + ID + ".sh": WORDS, "log/codex-tui.log": WORDS,
    **{name + ending: WORDS for ending in ("", "-shm", "-wal") for name in (
        "goals_1.sqlite", "logs_2.sqlite", "memories_1.sqlite", "queue_1.sqlite", "state_5.sqlite",
        "thread_history_1.sqlite", "turn_metadata_1.sqlite")},
    "thread-writer-locks/" + ID + ".lock": b"", ".sandbox_migration": b"v1\n", ".tmp/plugins.sync.lock": b"",
    "tmp/arg0-linux/codex-arg0/.lock": b"", "models_cache.json": b"{}", "version.json": b"{}",
    "app-server-daemon/daemon.pid": b"1", "packages/app-server-daemon/current/bin/codex": b"program",
    "worktrees/a7c6/app/main.rs": WORDS, "sign_in_of_a_later_version.json": SIGN_IN,
    # No names of profiles.
    "a.b.config.toml": SIGN_IN, ".config.toml": SIGN_IN, "work.config.toml.bak": SIGN_IN,
    "backup/work.config.toml": SIGN_IN, "folder.config.toml/sign-in": SIGN_IN,
}
# As its service has them in Linux's own log.
LOGS = "var/log/journal/0123456789abcdef0123456789abcdef/"
LOGGED = (b"\0\0_SYSTEMD_UNIT=cm-codex.service\0\0MESSAGE=ERROR request failed: error sending request for url (http://"
          + OLD_COMPUTER + b")\0")
# What Claude Manager put into Linux for it.
OURS = {
    "etc/codex/config.toml": NOTE + b'[mcp_servers.cm]\nurl = "http://' + OLD_COMPUTER + b'"\n',
    "etc/codex/requirements.toml": NOTE + b"allow_remote_control = false\n",
    "etc/cm/codex-servers.json": b'{"cm": "http://' + OLD_COMPUTER + b'"}',
    "etc/systemd/system/cm-codex.service": NOTE + b"[Service]\n",
    "etc/codex/.config.toml.cm-a1B2c3": b'url = "http://' + OLD_COMPUTER + b'"',
    "usr/local/bin/codex": b"#!/bin/sh\n" + NOTE,
    "usr/local/libexec/cm/codex-serve": b"#!/bin/sh\n" + NOTE + b"# " + OLD_COMPUTER,
    "usr/local/libexec/cm/codex-settings": b"#!/bin/sh\n" + NOTE,
    "usr/local/lib/cm/codex/0.180.0/bin/codex": b"program",
    LOGS + "system.journal": LOGGED,
}


class CodexCopyTests(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name) / "root"
        self.root.mkdir()

    def write(self, files, below=""):
        for name, contents in files.items():
            path = self.root / below / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(contents)

    def link(self, name, target):
        path = self.root / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.symlink_to(target)

    def copied(self):
        """Every file of the copy by its name, read from the copy itself."""
        listing, target = self.root.parent / "entries", self.root.parent / "target"
        MODULE.file_list(self.root, listing, USER)
        for name in MODULE.listed_paths(listing):
            original, copy = self.root / name, target / name
            if original.is_symlink():
                copy.symlink_to(os.readlink(original))
            elif original.is_dir():
                copy.mkdir()
            else:
                shutil.copy(original, copy)
        return {name: (target / name).read_bytes() for name, info in MODULE.entries(target)
                if (target / name).is_file() and not (target / name).is_symlink()}

    def refused(self, work):
        with self.assertRaises(MODULE.Refused) as refused:
            work()
        return str(refused.exception)

    def test_only_what_the_person_wrote_goes_along(self):
        for place in [HOME, "root/.codex", "Users/other/.codex", "home/zoe/.codex"]:
            self.write(THEIRS, place)
            self.write(CODEXS, place)
        self.write({"Users/example/notes.txt": b"mine", "etc/hosts": b"127.0.0.1 localhost\n",
                    "Users/example/.cache/cm/codex-images/host-1/picture-1.png": WORDS})
        self.write(OURS)
        self.link("etc/systemd/system/multi-user.target.wants/cm-codex.service", "../cm-codex.service")
        self.link("usr/local/lib/cm/codex/current", "0.180.0")

        copied = self.copied()
        for name, contents in copied.items():
            for secret in (SIGN_IN, NUMBER, WORDS, OLD_COMPUTER):
                self.assertNotIn(secret, contents, name)
        expected = {place + "/" + name: contents for name, contents in THEIRS.items()
                    for place in [HOME, "root/.codex", "Users/other/.codex", "home/zoe/.codex"]}
        expected.update({"Users/example/notes.txt": b"mine", "etc/hosts": b"127.0.0.1 localhost\n"})
        self.assertEqual(expected, copied)
        self.assertFalse((self.root.parent / "target/usr/local/lib/cm/codex").exists())
        self.assertFalse((self.root.parent / "target/etc/systemd/system/multi-user.target.wants/cm-codex.service")
                         .is_symlink())

    def test_a_projects_own_codex_folder_goes_along_whole(self):
        project = {"Users/example/app/.codex/" + name: b"theirs" for name in
                   ("config.toml", "hooks.json", "agents/reviewer.toml", "environments/one.toml", "log/kept")}
        self.write(project)
        self.assertEqual(project, self.copied())

    def test_another_folder_codex_was_told_to_use_keeps_its_sign_in_and_conversations_to_itself(self):
        self.write(THEIRS, "Users/example/.codex-work")
        self.write(CODEXS, "Users/example/.codex-work")
        copied = self.copied()
        for name, contents in copied.items():
            if "/worktrees/" not in name:
                self.assertNotIn(WORDS, contents, name)
            self.assertNotIn(NUMBER, contents, name)
            self.assertNotIn(AUTH, contents, name)
        for name, contents in THEIRS.items():
            self.assertEqual(contents, copied["Users/example/.codex-work/" + name])
        # It is the person's folder: what may be theirs goes along.
        self.assertIn("Users/example/.codex-work/worktrees/a7c6/app/main.rs", copied)

    def test_an_app_that_numbers_its_installation_too_keeps_its_files(self):
        app = {"opt/app/" + name: b"theirs" for name in ("installation_id", "log/one", "sessions/two", "secrets/three")}
        self.write(app)
        self.assertEqual(app, self.copied())

    def test_a_sign_in_saved_elsewhere_stays_too(self):
        other = {"Users/example/app/auth.json": b'{"tokens": {"access_token": "theirs", "refresh_token": "x"}}',
                 "Users/example/app/oauth.json": b"[]", "Users/example/app/auth.jsonl": b"{",
                 "Users/example/.config/containers/auth.json": b'{"auths": {}}'}
        self.write({**other, "Users/example/backup/auth.json": AUTH, "Users/example/backup/auth.json.old": AUTH,
                    "Users/example/work-auth.json": AUTH, "Users/example/backup/notes.txt": b"mine"})
        self.assertEqual({**other, "Users/example/backup/notes.txt": b"mine"}, self.copied())

    def test_links_and_second_names_take_nothing_out(self):
        self.write({"Users/example/keys/codex": AUTH, "Users/example/talks/2026/" + ROLLOUT: WORDS,
                    "Users/example/work/main.rs": b"mine", HOME + "/history.jsonl": WORDS})
        self.link(HOME + "/auth.json", "../keys/codex")
        self.link(HOME + "/sessions", USER + "/talks")
        self.link(HOME + "/installation_id", "../gone")
        self.link(HOME + "/mine", "../work")
        os.link(self.root / HOME / "history.jsonl", self.root / "Users/example/also.txt")
        self.assertEqual({"Users/example/work/main.rs": b"mine"}, self.copied())

    def test_no_link_of_codexs_folder_goes_along(self):
        self.write({"auth.json": AUTH, "skills/mine/SKILL.md": b"mine"}, HOME)
        self.write({"Users/example/dotfiles/config.toml": b"mine", "Users/example/dotfiles/skills/more/SKILL.md": b"mine"})
        for name, target in [("AGENTS.md", "auth.json"), ("work.config.toml", USER + "/.codex/auth.json"),
                             ("rules", "."), ("prompts", "/"), ("skills/mine/notes.md", "../../auth.json"),
                             ("skills/more", "../../dotfiles/skills/more"), ("agents/deep/one", "../../auth.json"),
                             ("config.toml", "../dotfiles/config.toml"), ("themes", "gone")]:
            self.link(HOME + "/" + name, target)
        # The same file under one more name.
        os.link(self.root / HOME / "auth.json", self.root / HOME / "night.config.toml")
        os.link(self.root / HOME / "auth.json", self.root / HOME / "skills/mine/data")
        self.assertEqual({HOME + "/skills/mine/SKILL.md": b"mine", "Users/example/dotfiles/config.toml": b"mine",
                          "Users/example/dotfiles/skills/more/SKILL.md": b"mine"}, self.copied())
        target = self.root.parent / "target"
        self.assertEqual([], [name for name, _ in MODULE.entries(target) if (target / name).is_symlink()])

    def test_a_folder_for_codex_within_another_keeps_to_itself(self):
        self.write({"installation_id": NUMBER, "auth.json": SIGN_IN, "sessions/one": WORDS, "config.toml": b"mine"},
                   HOME + "/skills/mine/home")
        self.write({"installation_id": NUMBER, "auth.json": SIGN_IN}, HOME)
        self.assertEqual({HOME + "/skills/mine/home/config.toml": b"mine"}, self.copied())

    def test_files_shared_with_a_worktree_go_along(self):
        # Package managers give every project the same file under one more name.
        self.write({"Users/example/store/library.js": b"shared"})
        tree = self.root / HOME / "worktrees/a7c6/app/node_modules"
        tree.mkdir(parents=True)
        os.link(self.root / "Users/example/store/library.js", tree / "library.js")
        self.assertEqual({"Users/example/store/library.js": b"shared"}, self.copied())

    def test_a_codex_folder_that_is_a_link(self):
        self.write(THEIRS, "Users/example/dotfiles/codex")
        self.write(CODEXS, "Users/example/dotfiles/codex")
        self.link(HOME, "dotfiles/codex")
        self.assertEqual({"Users/example/dotfiles/codex/" + name: contents for name, contents in THEIRS.items()},
                         self.copied())
        self.assertTrue((self.root.parent / "target" / HOME).is_symlink())

    def test_a_link_that_would_leave_everything_behind_is_refused(self):
        for target in (USER, "/", "/usr"):
            with self.subTest(target=target), tempfile.TemporaryDirectory() as folder:
                root = Path(folder) / "root"
                (root / "Users/example").mkdir(parents=True)
                (root / "usr").mkdir()
                (root / HOME).symlink_to(target)
                listing = Path(folder) / "entries"
                self.assertEqual("unsafe_session_alias",
                                 self.refused(lambda: MODULE.file_list(root, listing, USER)))
                self.assertEqual("unsafe_session_alias", self.refused(lambda: MODULE.codex_worktrees(root, USER)))

    def test_what_somebody_else_put_where_ours_go_stays_theirs(self):
        theirs = {"etc/codex/config.toml": b'model = "gpt-5.5"\n', "usr/local/bin/codex": b"#!/bin/sh\nexec mine\n",
                  "etc/codex/requirements.toml.before-claude-manager": b"theirs\n",
                  "etc/systemd/system/mine.service": b"[Service]\n", "usr/local/libexec/cm/session": b"#!/bin/sh\n"}
        # Ours after a power cut.
        self.write({**theirs, "etc/codex/requirements.toml": b""})
        self.assertEqual(theirs, self.copied())

    def test_ours_stay_behind_a_link_too(self):
        self.write({"srv/codex/config.toml": OURS["etc/codex/config.toml"], "srv/codex/mine.txt": b"mine"})
        self.link("etc/codex", "/srv/codex")
        self.link("usr/local/bin/codex", USER + "/bin/codex")
        self.write({"Users/example/bin/codex": b"mine " + NOTE})
        self.assertEqual({"srv/codex/mine.txt": b"mine", "Users/example/bin/codex": b"mine " + NOTE}, self.copied())
        self.assertTrue((self.root.parent / "target/usr/local/bin/codex").is_symlink())

    def test_logs_its_service_wrote_into_stay(self):
        self.write({LOGS + "system.journal": LOGGED, LOGS + "system@0-1-2.journal~": LOGGED,
                    # Longer than what is read at once, which ends within the words looked for.
                    LOGS + "system@0-3-4.journal": b"\0" * (4 * 1024 * 1024 - 9) + LOGGED})
        others = {LOGS + "user-501.journal": b"\0UNIT=cm-codex.service\0MESSAGE=Started",
                  LOGS + "system@0-5-6.journal": b"", "Users/example/notes.txt": LOGGED}
        self.write(others)
        self.assertEqual(others, self.copied())
        self.assertEqual("filesystem_read_failed", self.refused(lambda: MODULE.holds(self.root / "var/log", b"x")))

    def test_databases_the_person_moved_stay(self):
        self.write({"Users/example/fast/" + name: WORDS for name in
                    ("thread_history_1.sqlite", "thread_history_1.sqlite-wal", "state_5.sqlite")})
        mine = {"Users/example/fast/photos_1.sqlite3": b"mine", "Users/example/app/state_5.sqlite": b"mine"}
        self.write(mine)
        self.assertEqual(mine, self.copied())

    def test_worktrees_with_files_in_them_are_counted(self):
        self.assertEqual(0, MODULE.codex_worktrees(self.root, USER))
        for tree in ("a7c6/app/main.rs", "3b08/app/.git", "3b08/app/deep/er/file"):
            self.write({"worktrees/" + tree: b"mine"}, HOME)
        self.link(HOME + "/worktrees/ffff/link", "../nowhere")
        (self.root / HOME / "worktrees/0000/app").mkdir(parents=True)
        self.write({"worktrees/loose": b""}, HOME)
        self.link(HOME + "/worktrees/elsewhere", "/")
        self.assertEqual(3, MODULE.codex_worktrees(self.root, USER))
        self.write({"root/.codex/worktrees/1111/app/main.rs": b"mine"})
        self.assertEqual(4, MODULE.codex_worktrees(self.root, USER))

    def test_worktrees_kept_elsewhere_go_along_and_are_not_counted(self):
        self.write({"Users/example/trees/a7c6/app/main.rs": b"mine"})
        self.link(HOME + "/worktrees", "../trees")
        self.assertEqual(0, MODULE.codex_worktrees(self.root, USER))
        self.assertEqual({"Users/example/trees/a7c6/app/main.rs": b"mine"}, self.copied())

    def test_a_sign_in_in_a_keyring_stops_the_copy(self):
        ring = "Users/example/.local/share/keyrings/login.keyring"
        named = hashlib.md5(b"Codex Auth").hexdigest().encode()
        for held, stops in [(b"GnomeKeyring\n\r\0\n" + named, True), (b"[1]\nvalue=Codex Auth\n", True),
                            (b"GnomeKeyring\n\r\0\n" + hashlib.md5(b"Chrome Safe Storage").hexdigest().encode(), False)]:
            with self.subTest(held=held):
                self.write({ring: held})
                self.assertEqual(stops, MODULE.codex_in_keyring(self.root, USER))
        self.assertEqual({ring: held}, self.copied())
        self.write({ring: named})
        listing = self.root.parent / "more"
        self.assertEqual("codex_sign_in_in_keyring",
                         self.refused(lambda: MODULE.file_list(self.root, listing, USER)))


if __name__ == "__main__":
    unittest.main()
