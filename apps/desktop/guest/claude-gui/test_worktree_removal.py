"""Checks what worktrees.py changes, on scratch repositories made with real git: removing a
worktree with its branch, taking off the lock the tab's own `claude` left on it, or one that went
with an earlier start of Linux, and adding the CLI's folder to the exclude file.
Run: python3 -I test_worktree_removal.py

A process standing in a worktree, or the start of one, is a made-up /proc; the tab's own `claude`
is a function, and the pid and start the bridge learned of it are a pair.
"""

import os
import shutil
import stat
import subprocess
import threading
import time
import unittest
from unittest import mock

HERE = os.path.dirname(os.path.abspath(__file__))
with open(os.path.join(HERE, "scratch_repos.py"), encoding="utf-8") as source:
    exec(compile(source.read(), "scratch_repos.py", "exec"))  # noqa: S102

LINE = "/.claude/worktrees/\n"
# The real one, which the tests otherwise trade for one that deletes at once.
CLEAR_AWAY = PROGRAM["clear_away"]
# No waiting in earnest: a tab's `claude` here goes, or stays, at once.
QUICK = {"SETTLE_S": 0, "RECHECK_S": 0.01, "GONE_TIMEOUT_S": 5}
PLUGIN = (PID, START)


class WorktreeCase(ScratchCase):
    """A repository with one worktree the CLI made, and a made-up /proc beside it."""

    def setUp(self):
        super().setUp()
        self.root = self.repository()
        self.tree = self.worktree(self.root, "fix-login")
        self.proc = os.path.join(self.scratch, "proc")
        self.folder = os.path.join(self.root, ".claude", "worktrees")
        # What a removal set aside is deleted at once, and noted.
        self.cleared = []

        def clear_away(paths):
            self.cleared.append(list(paths))
            for path in paths:
                shutil.rmtree(path)

        patcher = mock.patch.dict(PROGRAM, {"clear_away": clear_away})
        patcher.start()
        self.addCleanup(patcher.stop)

    def add_all(self, folder):
        self.git(folder, "add", "--all")
        self.git(folder, "commit", "--quiet", "-m", "Add what is there")

    def asides(self):
        return sorted(name for name in os.listdir(self.folder) if name.startswith(".cm-"))

    def remove(self, path, is_forced=False, has_wait=False, folder=None, is_plugin_alive=lambda: False, plugin=PLUGIN):
        remove_worktree = PROGRAM["remove_worktree"]
        answer = remove_worktree(folder or self.root, path, is_forced, has_wait, is_plugin_alive, lambda: plugin, self.proc)
        self.assertEqual(answer.pop("type"), "worktree_removed")
        self.assertIs(answer["ok"], answer["reason"] in ("", "gone"))
        return answer["reason"], answer["isBranchDeleted"]

    def branches(self):
        return self.git(self.root, "branch", "--format=%(refname:short)").split()

    def listed(self):
        return [entry["worktree"] for entry in PROGRAM["listed_worktrees"](self.root)]


class RemovalTest(WorktreeCase):
    def test_a_clean_worktree_goes_with_its_branch(self):
        self.assertEqual(self.remove(self.tree), ("", True))
        self.assertFalse(os.path.lexists(self.tree))
        self.assertEqual((self.branches(), self.listed()), (["main"], [self.root]))

    def test_files_not_committed_keep_a_worktree_unless_forced(self):
        new = self.write(self.tree, "new.txt")
        self.assertEqual(self.remove(self.tree), ("dirty", False))
        os.remove(new)
        self.write(self.tree, "README.md", "changed\n")
        self.assertEqual(self.remove(self.tree), ("dirty", False))
        self.assertEqual((os.path.isdir(self.tree), self.branches()), (True, ["main", "worktree-fix-login"]))
        self.assertEqual(self.remove(self.tree, is_forced=True), ("", True))
        self.assertEqual((os.path.lexists(self.tree), self.branches()), (False, ["main"]))

    def test_commits_nobody_else_has_keep_a_worktree_unless_forced(self):
        self.commit(self.tree, "one.txt")
        self.assertEqual(self.remove(self.tree), ("dirty", False))
        self.assertTrue(os.path.isdir(self.tree))
        self.assertEqual(self.remove(self.tree, is_forced=True), ("", True))
        self.assertEqual(self.branches(), ["main"])

    def test_work_that_cannot_be_counted_keeps_a_worktree_unless_forced(self):
        self.git(self.tree, "checkout", "--quiet", "-b", "fix@home")
        self.assertEqual(self.remove(self.tree), ("dirty", False))
        with mock.patch.dict(PROGRAM, {"work_state": lambda path, branch, files=None: (None, 0)}):
            self.assertEqual(self.remove(self.tree), ("dirty", False))
        self.assertTrue(os.path.isdir(self.tree))
        self.assertEqual(self.remove(self.tree, is_forced=True), ("", False))

    def test_the_branch_stays_when_it_is_not_the_one_the_cli_made_for_the_worktree(self):
        named = self.worktree(self.root, "named", "feature/login")
        loose = os.path.join(self.root, ".claude", "worktrees", "loose")
        self.git(self.root, "worktree", "add", "--quiet", "--detach", loose)
        self.git(self.tree, "checkout", "--quiet", "-b", "other")
        for path in (named, loose, self.tree):
            self.assertEqual(self.remove(path), ("", False), path)
            self.assertFalse(os.path.lexists(path))
        self.assertEqual(self.branches(), ["feature/login", "main", "other", "worktree-fix-login"])

    def test_a_locked_worktree_is_left_alone(self):
        self.git(self.root, "worktree", "lock", self.tree)
        for is_forced in (False, True):
            self.assertEqual(self.remove(self.tree, is_forced), ("locked", False))
        self.assertTrue(os.path.isdir(self.tree))
        self.git(self.root, "worktree", "unlock", self.tree)
        self.assertEqual(self.remove(self.tree), ("", True))

    def test_a_worktree_some_process_stands_in_is_busy(self):
        os.makedirs(os.path.join(self.tree, "src"))
        os.makedirs(os.path.join(self.proc, "4242"))
        os.symlink(os.path.join(self.tree, "src"), os.path.join(self.proc, "4242", "cwd"))
        for is_forced in (False, True):
            self.assertEqual(self.remove(self.tree, is_forced), ("busy", False))
        self.assertTrue(os.path.isdir(self.tree))
        os.remove(os.path.join(self.proc, "4242", "cwd"))
        os.symlink(self.root, os.path.join(self.proc, "4242", "cwd"))
        self.assertEqual(self.remove(self.tree, True), ("", True))

    def test_the_bridges_own_git_in_the_worktree_is_nobody_using_it(self):
        own = 99999999
        os.makedirs(os.path.join(self.proc, str(own)))
        os.symlink(self.tree, os.path.join(self.proc, str(own), "cwd"))
        self.assertEqual(self.remove(self.tree), ("busy", False))
        PROGRAM["running_gits"].add(own)
        try:
            self.assertEqual(self.remove(self.tree), ("", True))
        finally:
            PROGRAM["running_gits"].discard(own)

    def test_only_a_worktree_under_the_clis_folder_of_this_repository_is_removed(self):
        outside = os.path.join(self.scratch, "outside")
        self.git(self.root, "worktree", "add", "--quiet", "-b", "outside", outside)
        other = self.repository("other")
        theirs = self.worktree(other, "fix-login")
        folder = os.path.join(self.root, ".claude", "worktrees")
        for path in (
            self.root,
            outside,
            theirs,
            folder,
            os.path.join(self.root, ".claude"),
            self.tree + "/",
            folder + "/./fix-login",
            folder + "/../worktrees/fix-login",
            os.path.relpath(self.tree, self.root),
            "/" + "x" * 4096,
            self.tree + "\x07",
            None,
            7,
            [self.tree],
        ):
            for is_forced in (False, True):
                self.assertEqual(self.remove(path, is_forced), ("refused", False), path)
        self.assertEqual(self.remove(self.tree, folder=self.scratch), ("refused", False))
        self.assertEqual(self.listed(), [self.root, outside, self.tree])
        self.assertTrue(all(os.path.isdir(path) for path in (self.root, outside, theirs, self.tree)))

    def test_one_codex_keeps_for_itself_is_refused(self):
        codexs = self.codexs_worktree(self.root)
        for is_forced in (False, True):
            self.assertEqual(self.remove(codexs, is_forced), ("refused", False))
        self.assertIn(codexs, self.listed())
        self.assertTrue(os.path.isdir(codexs))

    def test_the_worktree_the_tab_itself_stands_in_is_refused(self):
        os.makedirs(os.path.join(self.tree, "src"))
        for folder in (self.tree, os.path.join(self.tree, "src")):
            self.assertEqual(self.remove(self.tree, True, folder=folder), ("refused", False))
        self.assertTrue(os.path.isdir(self.tree))
        # Another worktree of the same repository is the tab's to remove.
        other = self.worktree(self.root, "other")
        self.assertEqual(self.remove(other, folder=self.tree), ("", True))

    def test_a_folder_git_does_not_list_is_done_with_and_never_deleted(self):
        folder = os.path.join(self.root, ".claude", "worktrees")
        plain = os.path.join(folder, "plain")
        clone = os.path.join(folder, "clone")
        inside = os.path.join(self.tree, "src")
        for path in (plain, clone, inside):
            os.makedirs(path)
            self.write(path, "kept.txt")
        self.git(clone, "init", "--quiet", "--initial-branch=main")
        for path in (plain, clone, inside, self.tree + " ", self.tree.replace("fix-login", "FIX-LOGIN"), folder + "/gone"):
            for is_forced in (False, True):
                self.assertEqual(self.remove(path, is_forced), ("gone", False), path)
        self.assertTrue(all(os.path.isfile(os.path.join(path, "kept.txt")) for path in (plain, clone, inside)))
        self.assertEqual(self.listed(), [self.root, self.tree])

    def test_a_worktree_that_went_already_is_done_with(self):
        deleted = self.worktree(self.root, "deleted")
        shutil.rmtree(deleted)
        self.git(self.root, "worktree", "remove", self.tree)
        for path in (self.tree, deleted):
            self.assertEqual(self.remove(path), ("gone", False))
        # Nothing was done for them: their branches are as they were left.
        self.assertEqual(self.branches(), ["main", "worktree-deleted", "worktree-fix-login"])

    def test_a_link_on_the_way_to_the_worktree_is_refused(self):
        os.rename(os.path.join(self.root, ".claude"), os.path.join(self.root, "elsewhere"))
        os.symlink("elsewhere", os.path.join(self.root, ".claude"))
        self.assertEqual(self.listed(), [self.root, self.tree])
        self.assertEqual(self.remove(self.tree, True), ("refused", False))
        self.assertTrue(os.path.isdir(os.path.join(self.root, "elsewhere", "worktrees", "fix-login")))

    def test_work_is_looked_for_in_the_files_set_aside_and_they_all_go_back(self):
        self.write(self.tree, "new.txt")
        self.write(self.tree, "src/deep/file.txt")
        self.write(self.tree, "README.md", "changed\n")
        before = self.git(self.tree, "status", "--porcelain")
        self.assertEqual(self.remove(self.tree), ("dirty", False))
        self.assertEqual(self.git(self.tree, "status", "--porcelain"), before)
        self.assertTrue(os.path.isfile(os.path.join(self.tree, "src", "deep", "file.txt")))
        self.assertEqual((self.asides(), self.cleared), ([], []))

    def test_git_gets_the_worktree_with_only_its_link_left_and_the_rest_is_cleared_after(self):
        for index in range(30):
            self.write(self.tree, f"src/part{index % 3}/file{index}.txt")
        self.add_all(self.tree)
        self.write(self.tree, "build/out.txt")
        self.commit(self.tree, ".gitignore", "build/\n")
        self.git(self.root, "merge", "--quiet", "--ff-only", "worktree-fix-login")
        real, seen = PROGRAM["run_git"], []

        def git(folder, arguments, *more, **options):
            if arguments[:2] == ["worktree", "remove"]:
                seen.append((arguments, sorted(os.listdir(self.tree))))
            return real(folder, arguments, *more, **options)

        with mock.patch.dict(PROGRAM, {"run_git": git}):
            self.assertEqual(self.remove(self.tree), ("", True))
        self.assertEqual(seen, [(["worktree", "remove", "--force", "--", self.tree], [".git"])])
        [[aside]] = self.cleared
        self.assertEqual(os.path.dirname(aside), self.folder)
        self.assertTrue(os.path.basename(aside).startswith(".cm-removing-"))
        self.assertEqual((os.path.lexists(self.tree), self.asides()), (False, []))
        self.assertEqual((self.branches(), self.listed()), (["main"], [self.root]))

    def test_a_worktree_with_submodules_is_left_to_git_unless_forced(self):
        self.write(self.root, ".gitmodules", "")
        self.commit(self.root, ".gitmodules")
        tree = self.worktree(self.root, "with-modules")
        real, seen = PROGRAM["run_git"], []

        def git(folder, arguments, *more, **options):
            if arguments[:2] == ["worktree", "remove"]:
                seen.append((arguments[2], sorted(os.listdir(tree))))
            return real(folder, arguments, *more, **options)

        with mock.patch.dict(PROGRAM, {"run_git": git}):
            self.assertEqual(self.remove(tree), ("", True))
        self.assertEqual(seen, [("--", [".git", ".gitmodules", "README.md"])])
        self.assertEqual(self.cleared, [])

    def test_a_removal_git_could_not_do_has_failed_and_puts_every_file_back(self):
        real = PROGRAM["run_git"]
        self.write(self.tree, "src/kept.txt")
        for code, is_forced in ((1, True), (None, True), (None, False), (1, False)):

            def git(folder, arguments, *more, code=code, **options):
                is_removal = arguments[:2] == ["worktree", "remove"]
                return (code, b"") if is_removal else real(folder, arguments, *more, **options)

            if not is_forced and self.git(self.tree, "status", "--porcelain"):
                self.add_all(self.tree)
                self.git(self.root, "merge", "--quiet", "--ff-only", "worktree-fix-login")
            with mock.patch.dict(PROGRAM, {"run_git": git}):
                self.assertEqual(self.remove(self.tree, is_forced), ("failed", False))
            self.assertEqual(sorted(os.listdir(self.tree)), [".git", "README.md", "src"])
            self.assertEqual(self.asides(), [])
        self.assertEqual(self.branches(), ["main", "worktree-fix-login"])

    def test_without_force_a_refusal_from_git_is_work_it_found(self):
        self.write(self.root, ".gitmodules", "")
        self.commit(self.root, ".gitmodules")
        tree = self.worktree(self.root, "with-modules")
        real = PROGRAM["run_git"]

        def git(folder, arguments, *more, **options):
            return (1, b"") if arguments[:2] == ["worktree", "remove"] else real(folder, arguments, *more, **options)

        with mock.patch.dict(PROGRAM, {"run_git": git}):
            self.assertEqual(self.remove(tree), ("dirty", False))
        self.assertTrue(os.path.isfile(os.path.join(tree, "README.md")))

    def test_what_cannot_go_back_keeps_its_folder_under_a_name_no_removal_clears(self):
        real = PROGRAM["run_git"]

        def git(folder, arguments, *more, **options):
            if arguments[:2] != ["worktree", "remove"]:
                return real(folder, arguments, *more, **options)
            self.write(self.tree, "README.md", "written meanwhile\n")
            return 1, b""

        with mock.patch.dict(PROGRAM, {"run_git": git}):
            self.assertEqual(self.remove(self.tree, True), ("failed", False))
        with open(os.path.join(self.tree, "README.md"), encoding="utf-8") as file:
            self.assertEqual(file.read(), "written meanwhile\n")
        [kept] = self.asides()
        self.assertTrue(kept.startswith(".cm-not-removed-"))
        self.assertEqual(os.listdir(os.path.join(self.folder, kept)), ["README.md"])
        os.utime(os.path.join(self.folder, kept), (0, 0))
        self.assertEqual(self.remove(self.tree, True), ("", True))
        self.assertEqual(self.asides(), [kept])

    def test_folders_a_stopped_removal_set_aside_are_cleared_with_the_next(self):
        old, new = (os.path.join(self.folder, f".cm-removing-{age}") for age in ("old", "new"))
        for folder in (old, new):
            self.write(folder, "src/file.txt")
        os.utime(old, (0, 0))
        link = os.path.join(self.folder, ".cm-removing-link")
        os.symlink(self.scratch, link)
        os.utime(link, (0, 0), follow_symlinks=False)
        self.assertEqual(self.remove(self.tree, True), ("", True))
        [[own, *stale]] = self.cleared
        self.assertEqual(stale, [old])
        self.assertEqual(self.asides(), [".cm-removing-link", ".cm-removing-new"])

    def test_what_was_set_aside_is_deleted_by_a_process_that_outlives_the_bridge(self):
        aside = os.path.join(self.folder, ".cm-removing-test")
        self.write(aside, "src/deep/file.txt")
        calls, real = [], subprocess.Popen

        def popen(command, **options):
            calls.append((command, options["start_new_session"]))
            return real(command, **options)

        with mock.patch.object(subprocess, "Popen", popen):
            CLEAR_AWAY([aside])
        self.assertEqual(calls, [(["rm", "-rf", "--", aside], True)])
        deadline = time.monotonic() + 10
        while os.path.lexists(aside) and time.monotonic() < deadline:
            time.sleep(0.02)
        self.assertFalse(os.path.lexists(aside))

    def test_the_removal_is_a_session_of_its_own_and_runs_no_hook(self):
        marker = os.path.join(self.scratch, "ran")
        hook = self.write(self.root, ".git/hooks/reference-transaction", f'#!/bin/sh\necho hook >> "{marker}"\n')
        os.chmod(hook, 0o755)
        calls, real = [], subprocess.Popen

        def popen(command, **options):
            calls.append((command[7:], options["start_new_session"]))
            return real(command, **options)

        with mock.patch.object(subprocess, "Popen", popen):
            self.assertEqual(self.remove(self.tree, True), ("", True))
        own = [command for command, is_detached in calls if is_detached]
        self.assertEqual(own, [["worktree", "remove", "--force", "--", self.tree], ["branch", "-D", "--", "worktree-fix-login"]])
        self.assertEqual([command[:2] for command, is_detached in calls if not is_detached][:2], [["rev-parse", "--path-format=absolute"], ["worktree", "list"]])
        self.assertFalse(os.path.exists(marker))
        # The scene does what it is meant to: a plain git runs the hook.
        self.git(self.root, "branch", "scratch")
        self.assertTrue(os.path.exists(marker))

    def test_waiting_gives_the_tabs_claude_time_to_go(self):
        asked = []

        def is_alive():
            asked.append(len(asked))
            return len(asked) < 4

        with mock.patch.dict(PROGRAM, QUICK):
            self.assertEqual(self.remove(self.tree, has_wait=True, is_plugin_alive=is_alive), ("", True))
        self.assertEqual(len(asked), 4)

    def test_a_claude_that_stays_keeps_its_worktree(self):
        with mock.patch.dict(PROGRAM, {**QUICK, "GONE_TIMEOUT_S": 0.1}):
            self.assertEqual(self.remove(self.tree, True, has_wait=True, is_plugin_alive=lambda: True), ("busy", False))
        self.assertTrue(os.path.isdir(self.tree))
        # From the list, the tab asking is alive and well: only who stands in the worktree counts.
        self.assertEqual(self.remove(self.tree, is_plugin_alive=lambda: True), ("", True))

    def test_a_process_still_in_the_worktree_is_waited_for_too(self):
        os.makedirs(os.path.join(self.proc, "4242"))
        os.symlink(self.tree, os.path.join(self.proc, "4242", "cwd"))
        looks = []

        def leaves_later(proc):
            looks.append(proc)
            if len(looks) == 3:
                shutil.rmtree(os.path.join(self.proc, "4242"))
            return real(proc)

        real = PROGRAM["working_directories"]
        with mock.patch.dict(PROGRAM, {**QUICK, "working_directories": leaves_later}):
            self.assertEqual(self.remove(self.tree, has_wait=True), ("", True))
        self.assertEqual(looks, [self.proc] * 3)

    def test_what_the_tabs_claude_did_on_its_way_out_is_seen_after_the_wait(self):
        held = self.worktree(self.root, "held")
        late = self.worktree(self.root, "late")
        self.git(self.root, "worktree", "lock", held)

        def goes(*arguments):
            def is_alive():
                self.git(self.root, "worktree", *arguments)
                return False

            return is_alive

        with mock.patch.dict(PROGRAM, QUICK):
            # It removed its own worktree, and left the branch to us no more.
            self.assertEqual(self.remove(self.tree, has_wait=True, is_plugin_alive=goes("remove", self.tree)), ("gone", False))
            # It held a lock while it ran.
            self.assertEqual(self.remove(held, has_wait=True, is_plugin_alive=goes("unlock", held)), ("", True))
            self.assertEqual(self.remove(late, has_wait=True, is_plugin_alive=goes("lock", late)), ("locked", False))
        self.assertEqual(self.listed(), [self.root, late])


class LeftLockTest(WorktreeCase):
    """The lock a hung-up `claude` leaves on its worktree, and every other lock, which stays."""

    def setUp(self):
        super().setUp()
        patcher = mock.patch.dict(PROGRAM, QUICK)
        patcher.start()
        self.addCleanup(patcher.stop)

    def lock(self, path, reason=lock_reason()):
        self.git(self.root, "worktree", "lock", "--reason", reason, path)

    def runs(self, pid=PID, start=START, name="claude"):
        """A process in the made-up /proc, as the tab's `claude` or one that took its pid."""
        self.write(os.path.join(self.proc, str(pid)), "stat", stat_line(pid, start, name))

    def release(self, path, has_wait=True, is_plugin_alive=lambda: False, plugin=PLUGIN, folder=None):
        release_worktree = PROGRAM["release_worktree"]
        answer = release_worktree(folder or self.root, path, has_wait, is_plugin_alive, lambda: plugin, self.proc)
        self.assertEqual(answer.pop("type"), "worktree_released")
        return answer["ok"]

    def test_the_lock_a_hung_up_claude_left_is_taken_off_and_the_worktree_removed(self):
        self.lock(self.tree)
        calls, real = [], subprocess.Popen

        def popen(command, **options):
            calls.append((command[7:], options["start_new_session"]))
            return real(command, **options)

        with mock.patch.object(subprocess, "Popen", popen):
            self.assertEqual(self.remove(self.tree, True, has_wait=True), ("", True))
        self.assertEqual((os.path.lexists(self.tree), self.branches()), (False, ["main"]))
        # Taken off by the bridge's own git, which a closing channel leaves be, and only then removed.
        own = [command for command, is_detached in calls if is_detached]
        self.assertEqual(own[0], ["worktree", "unlock", "--", self.tree])
        self.assertEqual(own[1][:2], ["worktree", "remove"])

    def test_a_pid_a_later_process_has_taken_is_the_claude_gone(self):
        self.runs(start=START + 900)
        self.lock(self.tree)
        with mock.patch.dict(PROGRAM, {"GONE_TIMEOUT_S": 0.1}):
            self.assertIs(self.release(self.tree, is_plugin_alive=lambda: True), True)
        self.assertIsNone(self.lock_of(self.tree))

    def test_the_lock_of_a_claude_still_running_stays(self):
        self.runs()
        self.lock(self.tree)
        with mock.patch.dict(PROGRAM, {"GONE_TIMEOUT_S": 0.1}):
            self.assertEqual(self.remove(self.tree, True, has_wait=True, is_plugin_alive=lambda: True), ("locked", False))
            self.assertIs(self.release(self.tree, is_plugin_alive=lambda: True), False)
        # Running, though its start cannot be read: alive all the same.
        shutil.rmtree(os.path.join(self.proc, str(PID)))
        with mock.patch.dict(PROGRAM, {"GONE_TIMEOUT_S": 0.1}):
            self.assertIs(self.release(self.tree, is_plugin_alive=lambda: True), False)
        self.assertEqual(self.lock_of(self.tree), lock_reason())
        self.assertTrue(os.path.isdir(self.tree))

    def test_a_lock_naming_another_process_stays(self):
        others = (
            lock_reason(pid=PID + 1),
            lock_reason(start=START + 1),
            lock_reason(start=START * 10),
            lock_reason(pid=PID * 10),
            lock_reason() + " for review",
            f"(pid {PID} start {START}) and more",
            "claude session fix-login on the Mac",
            "",
        )
        for reason in others:
            self.lock(self.tree, reason)
            self.assertEqual(self.remove(self.tree, True, has_wait=True), ("locked", False), reason)
            self.assertIs(self.release(self.tree), True, reason)
            self.assertEqual(self.lock_of(self.tree), reason)
            self.git(self.root, "worktree", "unlock", self.tree)
        self.assertTrue(os.path.isdir(self.tree))

    def test_nothing_is_taken_off_when_the_claudes_start_is_not_known(self):
        self.lock(self.tree)
        for plugin in ((PID, None), (None, None), (None, START)):
            self.assertEqual(self.remove(self.tree, True, has_wait=True, plugin=plugin), ("locked", False), plugin)
            self.assertIs(self.release(self.tree, plugin=plugin), True, plugin)
        self.assertEqual(self.lock_of(self.tree), lock_reason())

    def test_a_removal_from_the_list_takes_off_no_lock(self):
        self.lock(self.tree)
        self.assertEqual(self.remove(self.tree, True), ("locked", False))
        self.assertEqual(self.lock_of(self.tree), lock_reason())

    def test_a_release_takes_off_the_tabs_lock_and_leaves_the_others(self):
        theirs = self.worktree(self.root, "theirs")
        free = self.worktree(self.root, "free")
        self.lock(self.tree)
        self.lock(theirs, lock_reason(pid=1274, name="theirs"))
        self.assertEqual([self.release(path) for path in (self.tree, theirs, free)], [True, True, True])
        self.assertEqual([self.lock_of(path) for path in (self.tree, theirs, free)], [None, lock_reason(pid=1274, name="theirs"), None])
        # Released, nothing else: the worktrees and their branches stay.
        self.assertEqual(sorted(self.listed()), sorted([self.root, self.tree, theirs, free]))
        self.assertEqual(self.branches(), ["main", "worktree-fix-login", "worktree-free", "worktree-theirs"])

    def test_a_release_waits_for_the_tabs_claude_to_go(self):
        self.lock(self.tree)
        asked = []

        def is_alive():
            asked.append(len(asked))
            return len(asked) < 4

        self.assertIs(self.release(self.tree, is_plugin_alive=is_alive), True)
        # Four looks while it waits, and one more to be sure it is gone.
        self.assertEqual((len(asked), self.lock_of(self.tree)), (5, None))

    def test_a_release_checks_the_path_as_a_removal_does(self):
        self.lock(self.tree)
        outside = os.path.join(self.scratch, "outside")
        self.git(self.root, "worktree", "add", "--quiet", "-b", "outside", outside)
        self.lock(outside)
        for path in (self.root, outside, self.tree + "/", os.path.join(self.root, ".claude", "worktrees"), None, 7):
            self.assertIs(self.release(path), False, path)
        self.assertIs(self.release(self.tree, folder=self.tree), False)
        self.assertIs(self.release(self.tree, folder=self.scratch), False)
        self.assertEqual([self.lock_of(path) for path in (outside, self.tree)], [lock_reason()] * 2)
        # One git does not list holds no lock of the tab's.
        self.assertIs(self.release(os.path.join(self.root, ".claude", "worktrees", "gone")), True)

    def test_a_lock_git_would_not_take_off_is_still_the_tabs(self):
        self.lock(self.tree)
        real = PROGRAM["run_git"]

        def git(folder, arguments, *more, **options):
            return (1, b"") if arguments[:2] == ["worktree", "unlock"] else real(folder, arguments, *more, **options)

        with mock.patch.dict(PROGRAM, {"run_git": git}):
            self.assertIs(self.release(self.tree), False)
            self.assertEqual(self.remove(self.tree, True, has_wait=True), ("locked", False))
        self.assertEqual(self.lock_of(self.tree), lock_reason())

    def close(self, is_plugin_alive=lambda: False, folder=None):
        """The channel closes on a bridge whose tab stood in `folder`."""
        with mock.patch.object(os, "getcwd", lambda: folder or self.root):
            PROGRAM["release_left_worktrees"](is_plugin_alive, lambda: PLUGIN, self.proc)

    def meanwhile(self, happens):
        """`happens` once the lock was read, as the program looks whether its `claude` is gone."""
        real = PROGRAM["is_gone"]

        def is_gone(*arguments):
            happens()
            return real(*arguments)

        return mock.patch.dict(PROGRAM, {"is_gone": is_gone})

    def test_a_lock_that_changed_hands_as_it_was_looked_at_stays(self):
        theirs = lock_reason(pid=1274)

        def taken_over():
            self.git(self.root, "worktree", "unlock", self.tree)
            self.lock(self.tree, theirs)

        ways = {
            "a release": (lambda: self.release(self.tree), True),
            "a removal": (lambda: self.remove(self.tree, True, has_wait=True), ("locked", False)),
            "a closing channel": (self.close, None),
        }
        for name, (way, answer) in ways.items():
            self.lock(self.tree)
            with self.meanwhile(taken_over):
                self.assertEqual(way(), answer, name)
            self.assertEqual(self.lock_of(self.tree), theirs, name)
            self.git(self.root, "worktree", "unlock", self.tree)

    def test_a_worktree_that_went_as_its_lock_was_looked_at_is_done_with(self):
        second = self.worktree(self.root, "second")
        for path, way, answer in ((self.tree, self.release, True), (second, self.remove, ("gone", False))):

            def goes(path=path):
                self.git(self.root, "worktree", "unlock", path)
                self.git(self.root, "worktree", "remove", path)

            self.lock(path)
            with self.meanwhile(goes):
                self.assertEqual(way(path, has_wait=True), answer)
        self.assertEqual(self.listed(), [self.root])

    def test_a_closing_channel_takes_off_every_lock_the_claude_left_once_it_is_gone(self):
        second, theirs, free = (self.worktree(self.root, name) for name in ("second", "theirs", "free"))
        outside = os.path.join(self.scratch, "outside")
        self.git(self.root, "worktree", "add", "--quiet", "-b", "outside", outside)
        for path in (self.tree, outside):
            self.lock(path)
        # The one a subagent of the same `claude` worked in.
        self.lock(second, f"claude agent agent-a0123456789abcdef (pid {PID} start {START})")
        self.lock(theirs, lock_reason(pid=1274, name="theirs"))
        asked = []

        def is_alive():
            asked.append(self.lock_of(self.tree))
            return len(asked) < 4

        self.close(is_alive)
        # Nothing was taken off while it still ran.
        self.assertEqual(asked[:4], [lock_reason()] * 4)
        self.assertEqual([self.lock_of(path) for path in (self.tree, second, free)], [None] * 3)
        self.assertEqual([self.lock_of(path) for path in (theirs, outside)], [lock_reason(pid=1274, name="theirs"), lock_reason()])
        # The worktrees and what they hold stay.
        self.assertEqual(sorted(self.listed()), sorted([self.root, self.tree, second, theirs, free, outside]))
        self.assertTrue(os.path.isfile(os.path.join(self.tree, "README.md")))

    def test_a_closing_channel_leaves_the_lock_of_a_claude_that_goes_on(self):
        self.runs()
        self.lock(self.tree)
        with mock.patch.dict(PROGRAM, {"GONE_TIMEOUT_S": 0.1}):
            self.close(lambda: True)
        self.assertEqual(self.lock_of(self.tree), lock_reason())

    def test_a_closing_channel_lets_a_removal_under_way_end_first(self):
        self.lock(self.tree)
        held, seen = threading.Event(), []

        def removal(*_):
            held.wait(20)
            seen.append(self.lock_of(self.tree))
            return PROGRAM["removal_answer"]("dirty")

        command = {"type": "worktree_remove", "requestId": "w-1", "path": self.tree, "wait": True}
        with mock.patch.dict(PROGRAM, {"remove_worktree": removal, "worktree_changes": []}):
            PROGRAM["start_worktree"](lambda _: None, command, lambda: False, lambda: PLUGIN)
            threading.Timer(0.3, held.set).start()
            self.close()
        self.assertEqual((seen, self.lock_of(self.tree)), ([lock_reason()], None))

    def test_a_closing_channel_waits_and_lists_only_for_a_lock_of_its_own_claude(self):
        self.worktree(self.root, "free")
        self.lock(self.tree, lock_reason(pid=1274))
        ran, asked, real = [], [], PROGRAM["run_git"]

        def git(folder, arguments, *more, **options):
            ran.append(arguments[0])
            return real(folder, arguments, *more, **options)

        with mock.patch.dict(PROGRAM, {"run_git": git}):
            self.close(lambda: asked.append("alive"))
        self.assertEqual((ran, asked), (["rev-parse"], []))
        self.assertEqual(self.lock_of(self.tree), lock_reason(pid=1274))

    def test_a_channel_that_closes_outside_any_repository_ends_quietly(self):
        self.lock(self.tree)
        for folder in (self.scratch, os.path.join(self.scratch, "gone")):
            self.close(folder=folder)
        self.assertEqual(self.lock_of(self.tree), lock_reason())

    def test_the_start_is_field_22_whatever_the_process_is_called(self):
        process_start = PROGRAM["process_start"]
        for name in ("claude", "a b", "(x) (y)", ") 9 9 9", ""):
            self.runs(start=START, name=name)
            self.assertEqual(process_start(PID, self.proc), START, name)
        broken = (
            "",
            f"{PID} (claude S 1 2",
            f"{PID} (claude) S 1 2 3\n",
            stat_line(PID, "-5"),
            stat_line(PID, "1_000"),
            stat_line(PID, "9" * 21),
        )
        for text in broken:
            self.write(os.path.join(self.proc, str(PID)), "stat", text)
            self.assertIsNone(process_start(PID, self.proc), text)
        self.assertIsNone(process_start(PID + 1, self.proc))
        os.remove(os.path.join(self.proc, str(PID), "stat"))
        os.symlink(os.path.join(self.scratch, "elsewhere"), os.path.join(self.proc, str(PID), "stat"))
        self.write(self.scratch, "elsewhere", stat_line(PID, START))
        self.assertIsNone(process_start(PID, self.proc))


class CodexTest(WorktreeCase):
    """What stands in a worktree for a Codex conversation: Codex's shared server runs its commands and
    MCP servers, and keeps the latter for long after everybody has left the conversation."""

    SERVER = 300
    LINE = ("/usr/local/lib/cm/codex/current/bin/codex", "app-server", "--listen", "unix://")

    def setUp(self):
        super().setUp()
        self.process(self.SERVER, parent=1, session=self.SERVER, line=self.LINE, folder=self.scratch)

    def process(self, pid, parent, session, line=("node", "server.js"), folder=None):
        place = os.path.join(self.proc, str(pid))
        self.write(place, "stat", f"{pid} (a) S 1 (b) S {parent} {pid} {session} 0 -1 0\n")
        self.write(place, "cmdline", "\0".join(line) + "\0")
        os.symlink(folder or self.tree, os.path.join(place, "cwd"))

    def is_busy(self):
        [row] = PROGRAM["list_worktrees"](self.root, False, self.proc)["worktrees"]
        return row["isBusy"]

    def test_its_mcp_servers_are_nobody_using_the_worktree(self):
        self.process(301, parent=self.SERVER, session=self.SERVER, line=("sh", "-c", "node server.js; true"))
        self.process(302, parent=301, session=self.SERVER)
        self.assertIs(self.is_busy(), False)
        self.assertEqual(self.remove(self.tree), ("", True))

    def test_nor_are_they_in_one_codex_made_for_itself(self):
        codexs = self.codexs_worktree(self.root)

        def busy():
            rows = PROGRAM["list_worktrees"](self.root, False, self.proc)["worktrees"]
            return {row["name"]: row["isBusy"] for row in rows}

        self.process(301, parent=self.SERVER, session=self.SERVER, folder=codexs)
        self.assertEqual(busy(), {"fix-login": False, "8f5e": False})
        self.process(302, parent=self.SERVER, session=302, line=("sleep", "60"), folder=codexs)
        self.assertEqual(busy(), {"fix-login": False, "8f5e": True})

    def test_a_command_it_runs_is(self):
        self.process(301, parent=self.SERVER, session=301, line=("sleep", "60"))
        self.assertIs(self.is_busy(), True)
        self.assertEqual(self.remove(self.tree, is_forced=True), ("busy", False))

    def test_so_is_what_a_command_of_it_started(self):
        self.process(301, parent=self.SERVER, session=301, line=("bash", "-c", "make"), folder=self.scratch)
        self.process(302, parent=301, session=301, line=("make",))
        self.assertEqual(self.remove(self.tree), ("busy", False))

    def test_so_are_the_servers_of_a_codex_in_a_terminal(self):
        lines = (("codex",), ("codex", "exec", "look around"), ("node", "app-server"), ())
        for line in lines:
            self.process(400, parent=1, session=400, line=line, folder=self.scratch)
            self.process(401, parent=400, session=400)
            self.assertEqual(self.remove(self.tree), ("busy", False), line)
            for pid in ("400", "401"):
                shutil.rmtree(os.path.join(self.proc, pid))

    def test_so_is_one_nothing_can_be_told_of(self):
        self.process(301, parent=self.SERVER, session=self.SERVER)
        for name, text in (("stat", ""), ("stat", "301 (node) S"), ("stat", "301 (node) S x 1 1 1")):
            self.write(os.path.join(self.proc, "301"), name, text)
            self.assertIs(self.is_busy(), True, text)


class StoppedLinuxRemovalTest(RestartedCase, WorktreeCase):
    """A worktree whose lock a `claude` left when its Linux was stopped under it. How the list takes
    such a lock off is in test_worktrees.py."""

    def setUp(self):
        super().setUp()
        self.note(self.root)

    def test_a_worktree_held_when_linux_was_stopped_is_removed_after_the_next_start(self):
        second = self.worktree(self.root, "second")
        for path, has_wait in ((self.tree, False), (second, True)):
            self.hold(path)
            with mock.patch.dict(PROGRAM, QUICK):
                self.assertEqual(self.remove(path, has_wait=has_wait, plugin=(PID + 1, START)), ("", True))
        self.assertEqual((self.listed(), self.branches()), ([self.root], ["main"]))

    def test_any_other_lock_keeps_its_worktree(self):
        others = (
            # Another account's `claude`, which came to the same pid and start since.
            (lock_reason(), BOOTED + 5),
            (lock_reason(pid=PID + 1), BOOTED - 100),
            ("mine", BOOTED - 100),
        )
        for reason, written in others:
            self.hold(self.tree, reason, written)
            self.assertEqual(self.remove(self.tree, True), ("locked", False), reason)
            self.assertEqual(self.lock_of(self.tree), reason)
            self.git(self.root, "worktree", "unlock", self.tree)

    def test_a_worktree_something_stands_in_keeps_the_lock_it_has(self):
        self.hold(self.tree)
        os.makedirs(os.path.join(self.proc, "77"))
        os.symlink(self.tree, os.path.join(self.proc, "77", "cwd"))
        self.assertEqual(self.remove(self.tree, True), ("locked", False))
        self.assertEqual(self.lock_of(self.tree), lock_reason())

    def test_a_lock_that_changed_hands_as_it_was_looked_at_stays(self):
        self.hold(self.tree)
        theirs, real = lock_reason(pid=1274), PROGRAM["booted_at"]

        def booted_at(proc):
            self.git(self.root, "worktree", "unlock", self.tree)
            self.git(self.root, "worktree", "lock", "--reason", theirs, self.tree)
            return real(proc)

        with mock.patch.dict(PROGRAM, {"booted_at": booted_at}):
            self.assertEqual(self.remove(self.tree, True), ("locked", False))
        self.assertEqual(self.lock_of(self.tree), theirs)

    def test_on_a_windows_shared_folder_the_keeping_lock_takes_its_place(self):
        self.hold(self.tree)
        os.utime(os.path.join(self.root, ".git", "worktrees", "fix-login", "HEAD"), (0, 0))
        with mock.patch.dict(PROGRAM, {"WINDOWS_SHARES": self.scratch + "/"}):
            [row] = PROGRAM["list_worktrees"](self.root, False, self.proc)["worktrees"]
        self.assertEqual((row["isLocked"], self.lock_of(self.tree)), (False, PROGRAM["KEEP_REASON"]))


class KeepLockTest(WorktreeCase):
    """Worktrees on a Windows shared folder, whose Linux paths git on Windows cannot follow."""

    def setUp(self):
        super().setUp()
        patcher = mock.patch.dict(PROGRAM, {"WINDOWS_SHARES": self.scratch + "/"})
        patcher.start()
        self.addCleanup(patcher.stop)
        self.settle(self.tree)

    def settle(self, path):
        """As if the CLI set the worktree up a while ago."""
        os.utime(os.path.join(self.root, ".git", "worktrees", os.path.basename(path), "HEAD"), (0, 0))

    def lock(self, path=None):
        entries = {entry["worktree"]: entry for entry in PROGRAM["listed_worktrees"](self.root)}
        return entries[path or self.tree].get("locked")

    def rows(self):
        return {row["name"]: row for row in PROGRAM["list_worktrees"](self.root, False, self.proc)["worktrees"]}

    def test_listing_locks_a_worktree_nobody_holds_and_still_shows_it_free(self):
        for _ in range(2):
            self.assertIs(self.rows()["fix-login"]["isLocked"], False)
            self.assertEqual(self.lock(), PROGRAM["KEEP_REASON"])

    def test_off_a_windows_shared_folder_nothing_is_locked(self):
        with mock.patch.dict(PROGRAM, {"WINDOWS_SHARES": "/mnt/cm-host/"}):
            self.assertIs(self.rows()["fix-login"]["isLocked"], False)
        self.assertIsNone(self.lock())

    def test_a_worktree_just_set_up_stood_in_or_locked_otherwise_is_left_as_it_is(self):
        fresh = self.worktree(self.root, "fresh")
        theirs = self.worktree(self.root, "theirs")
        self.settle(theirs)
        self.git(self.root, "worktree", "lock", "--reason", "mine", theirs)
        os.makedirs(os.path.join(self.proc, "4242"))
        os.symlink(self.tree, os.path.join(self.proc, "4242", "cwd"))
        rows = self.rows()
        self.assertEqual([self.lock(path) for path in (fresh, self.tree, theirs)], [None, None, "mine"])
        self.assertEqual([rows[name]["isLocked"] for name in ("fresh", "fix-login", "theirs")], [False, False, True])

    def test_only_a_worktree_on_the_clis_own_branch_for_it_is_locked(self):
        task = self.worktree(self.root, "cm-helper-t7k2a", "cm/helper/t7k2a")
        moved = self.worktree(self.root, "moved", "feature/login")
        for path in (task, moved):
            self.settle(path)
        self.rows()
        self.assertEqual([self.lock(path) for path in (task, moved, self.tree)], [None, None, PROGRAM["KEEP_REASON"]])

    def test_git_prunes_a_worktree_it_cannot_find_unless_it_holds_the_keeping_lock(self):
        self.rows()
        admin = os.path.join(self.root, ".git", "worktrees", "fix-login")
        # What git on Windows reads there: a path it cannot follow.
        with open(os.path.join(admin, "gitdir"), "w", encoding="utf-8") as file:
            file.write("/mnt/cm-host/c/nowhere/.git\n")
        self.git(self.root, "worktree", "prune")
        self.assertTrue(os.path.isdir(admin))
        # Git there cannot name the worktree to unlock it: the lock goes as `git worktree unlock` takes it off.
        os.remove(os.path.join(admin, "locked"))
        self.git(self.root, "worktree", "prune")
        self.assertFalse(os.path.isdir(admin))

    def test_keeping_a_worktree_on_close_trades_the_left_lock_for_the_keeping_one(self):
        self.git(self.root, "worktree", "lock", "--reason", lock_reason(), self.tree)
        release = PROGRAM["release_worktree"]
        answer = release(self.root, self.tree, False, lambda: False, lambda: PLUGIN, self.proc)
        self.assertEqual(answer, {"type": "worktree_released", "ok": True})
        self.assertEqual(self.lock(), PROGRAM["KEEP_REASON"])

    def test_a_removal_takes_off_only_the_keeping_lock_and_puts_it_back_when_the_worktree_stays(self):
        self.rows()
        self.write(self.tree, "new.txt")
        self.assertEqual(self.remove(self.tree), ("dirty", False))
        self.assertEqual(self.lock(), PROGRAM["KEEP_REASON"])
        self.assertTrue(os.path.isfile(os.path.join(self.tree, "new.txt")))
        self.assertEqual(self.remove(self.tree, True), ("", True))
        self.assertEqual((os.path.lexists(self.tree), self.listed()), (False, [self.root]))
        theirs = self.worktree(self.root, "theirs")
        self.git(self.root, "worktree", "lock", "--reason", "mine", theirs)
        self.assertEqual(self.remove(theirs, True), ("locked", False))
        self.assertEqual(self.lock(theirs), "mine")


class IgnoreTest(ScratchCase):
    def setUp(self):
        super().setUp()
        self.root = self.repository()
        self.exclude = os.path.join(self.root, ".git", "info", "exclude")
        previous = os.umask(0o022)
        self.addCleanup(os.umask, previous)

    def ignore(self, folder=None):
        answer = PROGRAM["ignore_worktrees"](folder or self.root)
        self.assertEqual(answer.pop("type"), "worktree_ignored")
        return answer["ok"]

    def excluded(self):
        with open(self.exclude, encoding="utf-8") as file:
            return file.read()

    def test_a_new_exclude_file_holds_the_one_line(self):
        shutil.rmtree(os.path.dirname(self.exclude))
        self.assertIs(self.ignore(), True)
        self.assertEqual(self.excluded(), LINE)
        info = os.lstat(self.exclude)
        self.assertEqual((stat.S_ISREG(info.st_mode), stat.S_IMODE(info.st_mode)), (True, 0o644))

    def test_the_line_goes_after_what_the_file_holds(self):
        for held, written in (("", LINE), ("*.log\n", "*.log\n" + LINE), ("# notes\n*.log", "# notes\n*.log\n" + LINE)):
            self.write(self.root, ".git/info/exclude", held)
            self.assertIs(self.ignore(), True)
            self.assertEqual(self.excluded(), written)

    def test_git_ignores_the_folder_afterwards_and_nothing_is_added_twice(self):
        self.worktree(self.root, "x")
        self.assertEqual(self.git(self.root, "status", "--porcelain"), "?? .claude/")
        self.assertIs(PROGRAM["repo_info"](self.root)["isIgnored"], False)
        self.assertIs(self.ignore(), True)
        self.assertEqual(self.git(self.root, "status", "--porcelain"), "")
        self.assertIs(PROGRAM["repo_info"](self.root)["isIgnored"], True)
        written = self.excluded()
        self.assertIs(self.ignore(), True)
        self.assertEqual((self.excluded(), written.count(LINE)), (written, 1))

    def test_nothing_is_written_when_git_ignores_the_folder_already(self):
        self.commit(self.root, ".gitignore", ".claude/\n")
        before = self.excluded()
        self.assertIs(self.ignore(), True)
        self.assertEqual(self.excluded(), before)

    def test_a_linked_worktree_writes_the_repositorys_own_file(self):
        tree = self.worktree(self.root, "x")
        self.assertIs(self.ignore(tree), True)
        self.assertTrue(self.excluded().endswith(LINE))
        self.assertFalse(os.path.exists(os.path.join(self.root, ".git", "worktrees", "x", "info")))

    def test_a_link_where_the_file_should_be_is_refused(self):
        outside = self.write(self.scratch, "outside.txt", "theirs\n")
        within = self.write(self.root, ".git/description", "ours\n")
        for target in (outside, within):
            os.remove(self.exclude)
            os.symlink(target, self.exclude)
            self.assertIs(self.ignore(), False)
            with open(target, encoding="utf-8") as file:
                self.assertEqual(file.read(), "theirs\n" if target == outside else "ours\n")
        self.assertTrue(os.path.islink(self.exclude))

    def test_a_folder_that_leads_out_of_the_repository_is_refused(self):
        elsewhere = os.path.join(self.scratch, "elsewhere")
        os.rename(os.path.dirname(self.exclude), elsewhere)
        os.symlink(elsewhere, os.path.dirname(self.exclude))
        before = self.excluded()
        self.assertIs(self.ignore(), False)
        self.assertEqual(self.excluded(), before)

    def test_what_is_no_plain_file_is_refused(self):
        os.remove(self.exclude)
        os.makedirs(self.exclude)
        self.assertIs(self.ignore(), False)
        self.assertEqual(os.listdir(self.exclude), [])
        os.rmdir(self.exclude)
        os.mkfifo(self.exclude)
        # Git itself would wait at a pipe until it is killed; the write must not wait there too.
        with mock.patch.dict(PROGRAM, {"is_ignored": lambda root: None}):
            self.assertIs(self.ignore(), False)

    def test_a_folder_in_no_repository_has_nothing_to_write(self):
        self.assertIs(self.ignore(self.scratch), False)
        self.assertEqual(sorted(os.listdir(self.scratch)), ["home", "repo"])


if __name__ == "__main__":
    unittest.main()
