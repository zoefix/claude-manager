"""Checks notes.py: the shared notes folders of a group of sessions, the list of its sessions, the
sweep that removes a group's folder once none of them is left, and the bridge's notes commands.
Run: python3 -I test_notes.py

Everything happens in a scratch home folder; the session files the sweep looks for are made there.
"""

import io
import json
import os
import stat
import sys
import tempfile
import time
import unittest
from unittest import mock

HERE = os.path.dirname(os.path.abspath(__file__))
PARTS = ("history.py", "subagents.py", "branch.py", "gitrepo.py", "worktrees.py", "files.py", "notes.py", "mcpsources.py", "bridge.py")
SOURCE = ""
for part in PARTS:
    with open(os.path.join(HERE, part), encoding="utf-8") as source:
        SOURCE += source.read() + "\n"
# The app sends these files as one program; its name keeps `main()` from starting here.
PROGRAM = {"__name__": "combined"}
exec(compile(SOURCE, "combined", "exec"), PROGRAM)  # noqa: S102
# Anything a test forgets to point at its scratch folder fails instead of touching this machine.
PROGRAM.update(
    BASE=os.path.join(os.devnull, "cm"),
    MARKETPLACE=os.path.join(os.devnull, "marketplace"),
    NOTES_HOME=os.devnull,
)

make = PROGRAM["make_notes_folder"]
sweep = PROGRAM["sweep_notes"]
answer = PROGRAM["answer_notes"]
DAY = 24 * 3600
BAD_IDS = ("", "-g", "_g", "g/h", "..", "g h", "g\n", "g.h", "é", "g" * 129, None, 7, ["g"])


class NotesCase(unittest.TestCase):
    def setUp(self):
        # A Unix socket's path holds about a hundred bytes: a long TMPDIR leaves the bridge's no room.
        handle = tempfile.TemporaryDirectory(dir=None if len(tempfile.gettempdir()) < 60 else "/tmp")
        self.addCleanup(handle.cleanup)
        self.scratch = os.path.realpath(handle.name)
        self.home = os.path.join(self.scratch, "home")
        self.config = os.path.join(self.home, ".claude")
        self.root = os.path.join(self.home, ".local", "share", "claude-manager", "session-notes")
        self.outside = os.path.join(self.scratch, "outside")
        os.makedirs(self.home)
        os.makedirs(self.outside)
        for patcher in (
            mock.patch.dict(PROGRAM, {"NOTES_HOME": self.home}),
            mock.patch.dict(os.environ, {"CLAUDE_CONFIG_DIR": self.config}),
        ):
            patcher.start()
            self.addCleanup(patcher.stop)
        os.environ.pop("CODEX_HOME", None)

    def mode(self, *parts):
        return stat.S_IMODE(os.lstat(os.path.join(self.root, *parts)).st_mode)

    def members(self, group):
        with open(os.path.join(self.root, ".members", group), encoding="ascii") as file:
            return file.read()

    def session(self, key, project="-work-app"):
        """A session file of the CLI's, as it keeps one for a folder."""
        folder = os.path.join(self.config, "projects", project)
        os.makedirs(folder, exist_ok=True)
        with open(os.path.join(folder, f"{key}.jsonl"), "w", encoding="utf-8") as file:
            file.write("{}\n")

    def assert_untouched(self):
        self.assertEqual(os.listdir(self.outside), [])


class FolderTest(NotesCase):
    def test_makes_the_group_folder_private_and_answers_its_path(self):
        path = make("root-1")

        self.assertEqual(path, os.path.join(self.root, "root-1"))
        self.assertTrue(os.path.isdir(path))
        for parts in (("..",), (), ("root-1",)):
            self.assertEqual(self.mode(*parts), 0o700)

    def test_making_it_again_keeps_what_is_there(self):
        path = make("root-1")
        with open(os.path.join(path, "handover.md"), "w", encoding="utf-8") as file:
            file.write("notes")

        self.assertEqual(make("root-1"), path)
        self.assertEqual(os.listdir(path), ["handover.md"])

    def test_a_loose_folder_of_ours_is_made_private_and_the_persons_own_keep_their_mode(self):
        os.makedirs(os.path.join(self.root, "root-1"), mode=0o755)
        for folder in (self.root, os.path.dirname(self.root), os.path.join(self.home, ".local")):
            os.chmod(folder, 0o755)

        make("root-1")

        self.assertEqual([self.mode(), self.mode(".."), self.mode("root-1")], [0o700] * 3)
        self.assertEqual(stat.S_IMODE(os.lstat(os.path.join(self.home, ".local")).st_mode), 0o755)

    def test_refuses_ids_that_are_no_session_ids(self):
        for bad in BAD_IDS:
            with self.subTest(group=bad), self.assertRaises(ValueError):
                make(bad)
        self.assertEqual(os.listdir(self.home), [])

    def test_refuses_a_link_anywhere_on_the_way_and_writes_nothing_through_it(self):
        path = (".local", "share", "claude-manager", "session-notes", "root-1")
        for depth in range(len(path)):
            with self.subTest(link=path[depth]):
                os.makedirs(os.path.join(self.home, *path[:depth]), exist_ok=True)
                link = os.path.join(self.home, *path[: depth + 1])
                os.symlink(self.outside, link)

                with self.assertRaises(OSError):
                    make("root-1", "child-1")
                self.assert_untouched()
                os.unlink(link)

    def test_refuses_what_is_no_folder_of_this_users(self):
        os.makedirs(os.path.dirname(self.root))
        with open(self.root, "w", encoding="utf-8"):
            pass
        with self.assertRaises(OSError):
            make("root-1")
        os.unlink(self.root)

        with mock.patch("os.getuid", return_value=os.getuid() + 1), self.assertRaises(OSError):
            make("root-1")
        self.assertFalse(os.path.exists(self.root))


class MembersTest(NotesCase):
    def test_lists_each_session_of_the_group_once(self):
        for member in ("child-1", "child-2", "child-1"):
            make("root-1", member)

        self.assertEqual(self.members("root-1"), "child-1\nchild-2\n")
        self.assertEqual(self.mode(".members", "root-1"), 0o600)
        self.assertEqual(self.mode(".members"), 0o700)

    def test_a_full_list_takes_no_more(self):
        os.makedirs(os.path.join(self.root, ".members"))
        full = "".join(f"child-{index}\n" for index in range(1000))
        with open(os.path.join(self.root, ".members", "root-1"), "w", encoding="ascii") as file:
            file.write(full)

        with self.assertRaises(OSError):
            make("root-1", "child-new")
        make("root-1", "child-7")

        self.assertEqual(self.members("root-1"), full)

    def test_a_line_cut_short_is_ended_before_the_next(self):
        make("root-1")
        os.makedirs(os.path.join(self.root, ".members"))
        with open(os.path.join(self.root, ".members", "root-1"), "w", encoding="ascii") as file:
            file.write("child-1")

        make("root-1", "child-2")

        self.assertEqual(self.members("root-1"), "child-1\nchild-2\n")

    def test_refuses_ids_that_are_no_session_ids(self):
        # None is no member at all: the folder alone.
        for bad in (bad for bad in BAD_IDS if bad is not None):
            with self.subTest(member=bad), self.assertRaises(ValueError):
                make("root-1", bad)
        self.assertFalse(os.path.exists(self.root))

    def test_refuses_a_linked_list_and_writes_nothing_through_it(self):
        target = os.path.join(self.scratch, "target")
        with open(target, "w", encoding="ascii") as file:
            file.write("kept\n")
        make("root-1")
        os.makedirs(os.path.join(self.root, ".members"))
        os.symlink(target, os.path.join(self.root, ".members", "root-1"))

        with self.assertRaises(OSError):
            make("root-1", "child-1")

        with open(target, encoding="ascii") as file:
            self.assertEqual(file.read(), "kept\n")


class SweepTest(NotesCase):
    def setUp(self):
        super().setUp()
        # The folders are made now: a sweep three days on finds them past the two days' grace.
        self.later = time.time() + 3 * DAY
        os.makedirs(os.path.join(self.config, "projects"))

    def orphan(self, group="root-1", member="child-1"):
        path = make(group, member)
        os.makedirs(os.path.join(path, "deep", "deeper"), exist_ok=True)
        with open(os.path.join(path, "deep", "deeper", "notes.md"), "w", encoding="utf-8") as file:
            file.write("notes")
        return path

    def test_removes_a_group_none_of_whose_sessions_is_left(self):
        path = self.orphan()
        self.session("someone-else")

        self.assertIs(sweep(self.later), True)

        self.assertFalse(os.path.lexists(path))
        self.assertEqual(os.listdir(os.path.join(self.root, ".members")), [])

    def test_keeps_a_group_whose_root_or_a_member_has_its_session_file(self):
        for key in ("root-1", "child-1"):
            with self.subTest(session=key):
                path = self.orphan()
                self.session(key)

                self.assertIs(sweep(self.later), True)
                self.assertTrue(os.path.isdir(path))
                self.assertIn("child-1", self.members("root-1"))
                for name in os.listdir(os.path.join(self.config, "projects")):
                    os.unlink(os.path.join(self.config, "projects", name, f"{key}.jsonl"))
                os.unlink(os.path.join(self.root, ".swept"))

    def record(self, key, *folder, home=None):
        """A conversation's record, as Codex names it."""
        folder = os.path.join(home or os.path.join(self.home, ".codex"), *folder)
        os.makedirs(folder, exist_ok=True)
        with open(os.path.join(folder, f"rollout-2026-12-20T10-00-00-{key}.jsonl"), "w", encoding="utf-8"):
            pass

    def test_keeps_a_group_with_a_conversation_codex_has_a_record_of(self):
        keys = [f"019b4c1e-0000-7000-8000-00000000000{index}" for index in range(4)]
        self.record(keys[0], "sessions", "2026", "12", "20")
        self.record(keys[1], "archived_sessions")
        # As it is named once a turn was taken back.
        self.record(f"{keys[2]}_019b4c1e-0000-7000-8000-000000000009", "sessions", "2026", "12", "20")
        paths = [self.orphan(key, key) for key in keys]

        self.assertIs(sweep(self.later), True)

        self.assertEqual([os.path.isdir(path) for path in paths], [True, True, True, False])

    def test_looks_for_codexs_records_also_where_it_was_told_to_keep_them(self):
        keys = [f"019b4c1e-0000-7000-8000-00000000000{index}" for index in range(3)]
        self.record(keys[0], "sessions", "2026", "12", "20", home=self.outside)
        self.record(keys[1], "sessions", "2026", "12", "20")
        paths = [self.orphan(key, key) for key in keys]

        with mock.patch.dict(os.environ, {"CODEX_HOME": self.outside}):
            self.assertIs(sweep(self.later), True)

        self.assertEqual([os.path.isdir(path) for path in paths], [True, True, False])

    def test_keeps_a_group_that_changed_lately(self):
        path = self.orphan()

        self.assertIs(sweep(), True)
        self.assertTrue(os.path.isdir(path))

    def test_keeps_a_group_with_a_file_directly_in_it_that_changed_lately(self):
        path = self.orphan()
        note = os.path.join(path, "today.md")
        with open(note, "w", encoding="utf-8") as file:
            file.write("notes")
        os.utime(note, (self.later - 3600, self.later - 3600))

        self.assertIs(sweep(self.later), True)
        self.assertTrue(os.path.isfile(note))

    def test_never_follows_or_removes_through_a_link(self):
        with open(os.path.join(self.outside, "keep.md"), "w", encoding="utf-8") as file:
            file.write("keep")
        path = self.orphan()
        os.symlink(self.outside, os.path.join(path, "deep", "link"))
        os.symlink(os.path.join(self.outside, "keep.md"), os.path.join(path, "file-link"))
        os.symlink(self.outside, os.path.join(self.root, "root-2"))

        self.assertIs(sweep(self.later), True)

        self.assertFalse(os.path.lexists(path))
        self.assertTrue(os.path.islink(os.path.join(self.root, "root-2")))
        self.assertEqual(os.listdir(self.outside), ["keep.md"])

    def test_a_linked_folder_of_lists_removes_nothing(self):
        path = self.orphan()
        os.rename(os.path.join(self.root, ".members"), os.path.join(self.scratch, "members"))
        os.symlink(os.path.join(self.scratch, "members"), os.path.join(self.root, ".members"))

        sweep(self.later)

        self.assertTrue(os.path.isdir(path))
        self.assertEqual(os.listdir(os.path.join(self.scratch, "members")), ["root-1"])

    def test_without_every_session_listed_nothing_is_removed(self):
        path = self.orphan()
        os.rmdir(os.path.join(self.config, "projects"))

        sweep(self.later)

        self.assertTrue(os.path.isdir(path))

    def test_sweeps_at_most_once_a_day(self):
        self.assertIs(sweep(self.later), False)
        make("root-0")
        self.assertIs(sweep(self.later), True)
        path = self.orphan()

        self.assertIs(sweep(self.later + 3600), False)
        self.assertTrue(os.path.isdir(path))
        self.assertIs(sweep(self.later + DAY + 3600), True)
        self.assertFalse(os.path.lexists(path))

    def test_a_linked_stamp_stops_the_sweep(self):
        path = self.orphan()
        target = os.path.join(self.outside, "stamp")
        with open(target, "w", encoding="ascii"):
            pass
        os.utime(target, (0, 0))
        os.symlink(target, os.path.join(self.root, ".swept"))

        self.assertIs(sweep(self.later), False)

        self.assertTrue(os.path.isdir(path))
        self.assertEqual(os.stat(target).st_mtime, 0)

    def test_makes_nothing_where_there_are_no_notes(self):
        self.assertIs(sweep(self.later), False)
        self.assertEqual(sorted(os.listdir(self.home)), [".claude"])


class CommandTest(NotesCase):
    def test_a_folder_request_is_answered_with_its_path(self):
        sent = []
        answer(sent.append, {"type": "notes_folder", "requestId": "n-1", "group": "root-1"})

        path = os.path.join(self.root, "root-1")
        self.assertEqual(sent, [{"type": "notes_folder", "requestId": "n-1", "path": path}])

    def test_bad_input_is_answered_as_failed_and_never_raised(self):
        sent = []
        for bad in BAD_IDS:
            answer(sent.append, {"type": "notes_folder", "requestId": "n-1", "group": bad})
        with mock.patch.dict(PROGRAM, {"NOTES_HOME": os.devnull}):
            answer(sent.append, {"type": "notes_folder", "requestId": "n-2", "group": "root-1"})

        failed = [{"type": "notes_failed", "requestId": "n-1"}] * len(BAD_IDS)
        self.assertEqual(sent, failed + [{"type": "notes_failed", "requestId": "n-2"}])

    def test_a_request_without_a_good_id_is_dropped(self):
        sent = []
        for request in (None, 7, "N 1", "n" * 41):
            answer(sent.append, {"type": "notes_folder", "requestId": request, "group": "root-1"})

        self.assertEqual(sent, [])
        self.assertFalse(os.path.exists(self.root))

    def test_a_member_is_kept_without_an_answer_and_a_bad_one_is_dropped(self):
        sent = []
        answer(sent.append, {"type": "notes_member", "group": "root-1", "session": "child-1"})
        for bad in BAD_IDS:
            answer(sent.append, {"type": "notes_member", "group": "root-1", "session": bad})
            answer(sent.append, {"type": "notes_member", "group": bad, "session": "child-2"})

        answer(sent.append, {"type": "notes_member", "group": "root-2"})

        self.assertEqual(sent, [])
        self.assertEqual(self.members("root-1"), "child-1\n")
        self.assertEqual(sorted(os.listdir(self.root)), [".members", "root-1"])

    def test_an_answer_that_cannot_be_sent_is_not_raised(self):
        def broken(message):
            raise BrokenPipeError

        answer(broken, {"type": "notes_folder", "requestId": "n-1", "group": "root-1"})

    def test_the_bridge_answers_and_keeps_going_past_bad_notes_commands(self):
        base = os.path.join(self.scratch, "cm")
        swept = []
        doubles = {
            "BASE": base,
            "install_marketplace": lambda files, target, root: "current",
            "cli_version": lambda: "2.1.325",
            "start_notes_sweep": lambda: swept.append(True),
        }
        commands = [
            {"type": "init", "token": "7" * 64, "session": "a" * 16, "files": {"hooks/register.ts": "export {};\n"}},
            {"type": "notes_folder", "requestId": "n-1", "group": "../etc"},
            {"type": "notes_folder", "requestId": "n-2", "group": ["root-1"]},
            {"type": "notes_member", "group": "root-1", "session": {"id": 1}},
            {"type": "notes_folder", "requestId": 3, "group": "root-1"},
            {"type": "notes_member", "group": "root-1", "session": "child-1"},
            {"type": "notes_folder", "requestId": "n-4", "group": "root-1"},
        ]
        stdin = io.StringIO("".join(json.dumps(command) + "\n" for command in commands))
        stdout = io.StringIO()
        with mock.patch.dict(PROGRAM, doubles), mock.patch.object(sys, "stdin", stdin):
            with mock.patch.object(sys, "stdout", stdout):
                PROGRAM["main"]()

        lines = [json.loads(line) for line in stdout.getvalue().splitlines()]
        self.assertEqual(lines[0]["type"], "ready")
        self.assertEqual(
            lines[1:],
            [
                {"type": "notes_failed", "requestId": "n-1"},
                {"type": "notes_failed", "requestId": "n-2"},
                {"type": "notes_folder", "requestId": "n-4", "path": os.path.join(self.root, "root-1")},
            ],
        )
        self.assertEqual(swept, [True])
        self.assertEqual(self.members("root-1"), "child-1\n")


if __name__ == "__main__":
    unittest.main()
