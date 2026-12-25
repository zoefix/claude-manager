"""Checks what the relay does with git worktrees: its program on its input, a made-up app-server on
the socket, real repositories made for one test. Run: python3 -I test_worktrees.py

The list, the removal and the locks it shares with the bridge have their own tests beside that one
(../claude-gui/test_worktrees.py, test_worktree_removal.py).
"""

import json
import os
import re
import subprocess
import time
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
for name in ("assemble.py", "fake_server.py", "running.py"):
    with open(os.path.join(HERE, name), encoding="utf-8") as source:
        exec(compile(source.read(), name, "exec"))  # noqa: S102
SCRATCH = {"__file__": os.path.join(HERE, "../claude-gui/scratch_repos.py"), "__name__": "scratch_repos"}
with open(SCRATCH["__file__"], encoding="utf-8") as source:
    exec(compile(source.read(), "scratch_repos.py", "exec"), SCRATCH)  # noqa: S102
ScratchCase, lock_reason, STOPPED = SCRATCH["ScratchCase"], SCRATCH["lock_reason"], SCRATCH["STOPPED"]

has_proc = unittest.skipUnless(os.path.isdir("/proc/self"), "asks /proc about the running programs")


class TreeTest(RelayTest, ScratchCase):
    def setUp(self):
        ScratchCase.setUp(self)
        RelayTest.setUp(self)
        self.root = self.repository()

    def tree(self, name="fix-login"):
        return os.path.join(self.root, ".claude", "worktrees", name)

    def branches(self):
        return self.git(self.root, "branch", "--format=%(refname:short)").split()

    def head(self, folder):
        return self.git(folder, "rev-parse", "HEAD")

    def remote(self, branch="main", is_told=True):
        """The remote as a clone knows it, a commit behind what is here."""
        commit = self.head(self.root)
        # With a remote like a clone's, git has a new branch follow the remote's unless told a commit.
        self.git(self.root, "config", "remote.origin.url", os.path.join(self.scratch, "origin"))
        self.git(self.root, "config", "remote.origin.fetch", "+refs/heads/*:refs/remotes/origin/*")
        self.git(self.root, "update-ref", f"refs/remotes/origin/{branch}", commit)
        if is_told:
            self.git(self.root, "symbolic-ref", "refs/remotes/origin/HEAD", f"refs/remotes/origin/{branch}")
        self.commit(self.root, "newer.txt")
        return commit

    def begin(self, folder=None, **worktree):
        """A relay that is to begin in a worktree."""
        return self.run_relay(cwd=folder or self.root, worktree=worktree)

    def opened(self, **worktree):
        """(the server, the relay, what it said of its worktree)"""
        server, relay = self.serve(), self.begin(**worktree)
        told = relay.wait_type("worktree_opened")
        server.greet()
        relay.wait_type("ready")
        return server, relay, told

    def refused(self, folder=None, **worktree):
        """Why a relay did not begin in its worktree: the app's word, git's words."""
        relay = self.begin(folder, **worktree)
        failed = relay.wait_type("failed")
        self.assertEqual(relay.end(), (0, b""))
        self.assertEqual(failed["reason"], "worktree")
        self.assertEqual([json.loads(line)["type"] for line in relay.lines], ["worktree_opening", "failed"])
        return failed["message"], failed["said"]

    def answer(self, relay, request, **command):
        relay.write({"requestId": request, **command})
        return relay.wait(lambda message: message.get("requestId") == request)

    def close(self, relay):
        relay.process.stdin.close()
        self.assertEqual(relay.end(), (0, b""))

    def where(self, relay):
        return os.readlink(f"/proc/{relay.process.pid}/cwd")

    def is_relays(self, path, relay):
        """Whether the lock on a worktree names this relay."""
        return re.search(rf"\(pid {relay.process.pid} start [0-9]+\)$", self.lock_of(path) or "") is not None


class BeginningTest(TreeTest):
    def test_it_is_made_from_the_remotes_branch_before_the_relay_is_ready(self):
        there = self.remote()
        _, relay, told = self.opened(name="fix-login", base="fresh")
        expected = {"path": self.tree(), "name": "fix-login", "change": "created", "branch": "worktree-fix-login"}
        self.assertEqual(told, {"type": "worktree_opened", **expected, "base": "fresh", "defaultBranch": "main"})
        kinds = [json.loads(line)["type"] for line in relay.lines]
        self.assertEqual(kinds, ["worktree_opening", "worktree_opened", "ready"])
        self.assertEqual(self.head(self.tree()), there)
        self.assertEqual(self.git(self.tree(), "status", "--porcelain"), "")
        self.assertEqual(self.git(self.root, "config", "--default", "", "--get", "branch.worktree-fix-login.merge"), "")

    def test_it_begins_where_the_folder_is_when_asked_to(self):
        self.remote()
        told = self.opened(name="fix-login", base="head")[2]
        self.assertEqual((told["base"], told["defaultBranch"]), ("head", None))
        self.assertEqual(self.head(self.tree()), self.head(self.root))

    def test_without_a_remote_it_begins_where_the_folder_is_and_says_so(self):
        told = self.opened(name="fix-login", base="fresh")[2]
        self.assertEqual((told["base"], told["defaultBranch"]), ("head", None))
        self.assertEqual(self.head(self.tree()), self.head(self.root))

    def test_a_remote_git_noted_no_default_branch_of(self):
        there = self.remote("master", is_told=False)
        told = self.opened(name="fix-login", base="fresh")[2]
        self.assertEqual((told["base"], told["defaultBranch"]), ("fresh", "master"))
        self.assertEqual(self.head(self.tree()), there)

    def test_one_without_a_name_gets_one(self):
        told = self.opened(name=None, base="fresh")[2]
        self.assertRegex(told["name"], r"^[a-z]+-[a-z]+$")
        self.assertEqual(told["branch"], "worktree-" + told["name"])
        self.assertTrue(os.path.isfile(os.path.join(self.tree(told["name"]), "README.md")))

    def test_a_name_that_is_there_is_opened_as_it_is(self):
        path = self.worktree(self.root, "fix-login", "topic")
        self.write(path, "work.txt")
        for is_existing in (True, False):
            with self.subTest(is_existing=is_existing):
                server, relay, told = self.opened(name="fix-login", base="fresh", isExisting=is_existing)
                self.assertEqual((told["change"], told["branch"], told["base"]), ("opened", "topic", None))
                self.assertTrue(os.path.isfile(os.path.join(path, "work.txt")))
                self.close(relay)
                server.close()
                os.unlink(server.path)

    def test_a_tab_in_a_worktree_makes_the_next_beside_it(self):
        first = self.worktree(self.root, "first")
        self.commit(first, "here.txt")
        relay = self.begin(first, name="second", base="head")
        self.assertEqual(relay.wait_type("worktree_opened")["path"], self.tree("second"))
        self.assertEqual(self.head(self.tree("second")), self.head(first))

    def test_the_branch_of_one_that_is_gone_is_begun_anew(self):
        path = self.worktree(self.root, "fix-login")
        self.git(self.root, "worktree", "remove", path)
        self.commit(self.root, "newer.txt")
        self.opened(name="fix-login", base="head")
        self.assertEqual(self.head(path), self.head(self.root))

    def test_one_whose_folder_was_deleted_by_hand_is_made_again(self):
        path = self.worktree(self.root, "fix-login")
        os.rename(path, os.path.join(self.scratch, "aside"))
        self.assertEqual(self.opened(name="fix-login", base="head")[2]["change"], "created")
        self.assertTrue(os.path.isfile(os.path.join(path, "README.md")))


class RefusalTest(TreeTest):
    def test_no_repository(self):
        folder = os.path.join(self.scratch, "plain")
        os.makedirs(folder)
        self.assertEqual(self.refused(folder, name="fix-login"), ("not_repository", None))
        self.assertEqual(os.listdir(folder), [])

    def test_no_commits(self):
        folder = os.path.join(self.scratch, "empty")
        os.makedirs(folder)
        self.git(folder, "init", "--quiet")
        self.assertEqual(self.refused(folder, name="fix-login"), ("no_commits", None))

    def test_names_that_are_no_folder_or_no_branch(self):
        for name in ("", "../out", "a/b", ".hidden", "a..b", "a.lock", "a.", "-f", "x" * 65, 7):
            with self.subTest(name=name):
                self.assertEqual(self.refused(name=name), ("name", None))
        self.assertFalse(os.path.exists(os.path.join(self.root, ".claude")))

    def test_one_that_was_there_and_is_gone(self):
        self.assertEqual(self.refused(name="fix-login", isExisting=True), ("gone", None))
        self.assertFalse(os.path.exists(os.path.join(self.root, ".claude")))

    def test_a_folder_in_the_way_is_left_alone(self):
        path = self.write(self.tree(), "mine.txt")
        self.assertEqual(self.refused(name="fix-login"), ("taken", None))
        self.assertTrue(os.path.isfile(path))
        self.assertEqual(self.branches(), ["main"])

    def test_a_folder_reached_through_a_link(self):
        elsewhere = os.path.join(self.scratch, "elsewhere")
        os.makedirs(elsewhere)
        os.symlink(elsewhere, os.path.join(self.root, ".claude"))
        self.assertEqual(self.refused(name="fix-login"), ("failed", ".claude is not a plain folder"))
        self.assertEqual((os.listdir(elsewhere), self.branches()), ([], ["main"]))

    def test_a_branch_whose_commits_would_be_lost(self):
        path = self.worktree(self.root, "fix-login")
        self.commit(path, "work.txt")
        work = self.head(path)
        self.git(self.root, "worktree", "remove", path)
        self.assertEqual(self.refused(name="fix-login"), ("branch", None))
        self.assertEqual(self.git(self.root, "rev-parse", "worktree-fix-login"), work)
        self.git(self.root, "branch", "kept", work)
        self.opened(name="fix-login", base="head")

    def test_a_branch_that_is_out_elsewhere(self):
        self.git(self.root, "worktree", "add", "--quiet", "-b", "worktree-fix-login", os.path.join(self.scratch, "other"))
        self.assertEqual(self.refused(name="fix-login"), ("branch", None))

    def filtered(self, command):
        """A repository whose checkout runs `command` over one of its files."""
        self.commit(self.root, ".gitattributes", "*.odd filter=odd\n")
        self.commit(self.root, "a.odd")
        for name, value in (("smudge", command), ("required", "true")):
            self.git(self.root, "config", f"filter.odd.{name}", value)

    def test_what_git_said_goes_to_the_person_and_nothing_stays(self):
        self.filtered("false")
        kind, said = self.refused(name="fix-login")
        self.assertEqual((kind, said), ("failed", "fatal: a.odd: smudge filter odd failed"))
        self.assertFalse(os.path.exists(self.tree()))
        self.assertEqual(self.branches(), ["main"])
        self.assertEqual(len(self.git(self.root, "worktree", "list").splitlines()), 1)

    def test_one_that_takes_for_ever_is_given_up(self):
        self.filtered("sleep 60")
        relay = self.run_relay(quicker(SOURCE, "ADD_TIMEOUT_S", 0.5), cwd=self.root, worktree={"name": "fix-login"})
        self.assertEqual(relay.wait_type("failed")["message"], "slow")
        self.assertEqual(relay.end(), (0, b""))
        self.assertFalse(os.path.exists(self.tree()))
        self.assertEqual(self.branches(), ["main"])

    def test_a_conversation_closed_meanwhile_leaves_nothing(self):
        self.filtered("sleep 60")
        relay = self.begin(name="fix-login")
        self.assertTrue(self.until(lambda: os.path.isdir(self.tree())))
        began = time.monotonic()
        self.close(relay)
        self.assertLess(time.monotonic() - began, 10)
        self.assertFalse(os.path.exists(self.tree()))
        self.assertEqual(self.branches(), ["main"])


@has_proc
class HoldingTest(TreeTest):
    def test_the_relay_stands_in_it_and_has_it_locked_until_it_ends(self):
        for name, is_signalled in (("one", False), ("two", True)):
            with self.subTest(name=name):
                server, relay, _ = self.opened(name=name, base="head")
                path = self.tree(name)
                self.assertEqual(self.where(relay), path)
                self.assertTrue(self.is_relays(path, relay))
                [note] = os.listdir(os.path.join(self.home, ".cache", "cm"))
                self.assertIn(f"-{relay.process.pid}-", note)
                if is_signalled:
                    relay.process.terminate()
                    self.assertEqual(relay.end(), (0, b""))
                else:
                    self.close(relay)
                self.assertIsNone(self.lock_of(path))
                os.unlink(os.path.join(self.home, ".cache", "cm", note))
                server.close()
                os.unlink(server.path)

    def test_the_lock_is_there_from_the_first_moment(self):
        self.commit(self.root, ".gitattributes", "*.odd filter=odd\n")
        self.commit(self.root, "a.odd")
        self.git(self.root, "config", "filter.odd.smudge", "sleep 1; cat")
        relay = self.begin(name="fix-login")
        self.assertTrue(self.until(lambda: os.path.exists(os.path.join(self.tree(), ".git"))))
        self.assertTrue(self.is_relays(self.tree(), relay))
        relay.wait_type("worktree_opened")

    def test_what_the_app_asks_is_meant_from_the_tabs_folder(self):
        _, relay, told = self.opened(name="fix-login", base="head")
        [row] = self.answer(relay, "l-1", type="list_worktrees", detail=True)["worktrees"]
        self.assertEqual((row["path"], row["isBusy"], row["isLocked"], row["changes"]), (told["path"], True, True, 0))
        status = self.answer(relay, "s-1", type="worktree_status", path=told["path"], detail=True)["worktree"]
        self.assertEqual((status["name"], status["branch"], status["isManaged"]), ("fix-login", told["branch"], True))
        self.assertEqual(self.answer(relay, "r-1", type="repo_info")["branch"], "main")
        self.write(self.tree(), "only-here.txt")
        self.assertNotIn("only-here", json.dumps(self.answer(relay, "f-1", type="list_files", query="only", limit=5)))
        files = self.answer(relay, "f-2", type="list_files", query="only", limit=5, root=told["path"])
        self.assertIn("only-here.txt", json.dumps(files))

    def test_nobody_else_removes_it_while_the_conversation_is_open(self):
        _, relay, told = self.opened(name="fix-login", base="head")
        for request, is_forced in (("w-1", False), ("w-2", True)):
            gone = self.answer(relay, request, type="worktree_remove", path=told["path"], force=is_forced)
            self.assertEqual((gone["ok"], gone["reason"]), (False, "locked"))
        self.git(self.root, "worktree", "unlock", told["path"])
        other = self.run_relay(cwd=self.root)
        gone = self.answer(other, "w-3", type="worktree_remove", path=told["path"], force=True)
        self.assertEqual((gone["ok"], gone["reason"]), (False, "busy"))
        self.close(relay)
        gone = self.answer(other, "w-4", type="worktree_remove", path=told["path"])
        self.assertEqual((gone["ok"], gone["isBranchDeleted"]), (True, True))

    def test_a_second_conversation_leaves_the_firsts_lock_and_takes_over_later(self):
        server, first, told = self.opened(name="fix-login", base="head")
        first_connection = server.connection, server.file
        second = self.begin(name="fix-login")
        second.wait_type("worktree_opened")
        server.greet()
        second.wait_type("ready")
        self.assertTrue(self.is_relays(told["path"], first))
        self.close(first)
        self.assertIsNone(self.lock_of(told["path"]))
        self.assertEqual(self.where(second), told["path"])
        for method in ("turn/start", "review/start"):
            with self.subTest(method):
                second.write({"id": method, "method": method, "params": {"threadId": "t"}})
                self.assertTrue(self.until(lambda: self.is_relays(told["path"], second)))
                self.git(self.root, "worktree", "unlock", told["path"])
        for part in reversed(first_connection):
            part.close()

    def test_a_killed_relays_lock_is_taken_over(self):
        server, first, told = self.opened(name="fix-login", base="head")
        first.process.kill()
        first.process.wait()
        self.assertTrue(self.is_relays(told["path"], first))
        server.close()
        os.unlink(server.path)
        _, second, _ = self.opened(name="fix-login", base="head")
        self.assertTrue(self.is_relays(told["path"], second))
        self.close(second)
        self.assertIsNone(self.lock_of(told["path"]))

    def test_a_running_claudes_lock_stays(self):
        path = self.worktree(self.root, "fix-login")
        held = subprocess.Popen(["sleep", "60"])
        self.addCleanup(held.wait)
        self.addCleanup(held.kill)
        with open(f"/proc/{held.pid}/stat") as file:
            reason = lock_reason(held.pid, int(file.read().split()[21]))
        self.git(self.root, "worktree", "lock", "--reason", reason, path)
        _, relay, _ = self.opened(name="fix-login", base="head")
        self.assertEqual(self.lock_of(path), reason)
        self.close(relay)
        self.assertEqual(self.lock_of(path), reason)

    def left_by_a_stop(self, path, name="fix-login"):
        """The lock and the note of a relay whose Linux was stopped under it."""
        self.git(self.root, "worktree", "lock", "--reason", f"codex session {name} (pid 4242 start 54063)", path)
        os.utime(self.git(path, "rev-parse", "--path-format=absolute", "--git-path", "locked"), (1000, 1000))
        base = os.path.join(self.home, ".cache", "cm")
        os.makedirs(base)
        key = SCRATCH["PROGRAM"]["repository_key"](os.path.join(self.root, ".git"))
        self.write(base, f"claude-{STOPPED}-4242-54063-{key}", "")

    def test_a_lock_from_before_linux_started_again_is_taken_over(self):
        path = self.worktree(self.root, "fix-login")
        self.write(path, "work.txt")
        self.left_by_a_stop(path)
        _, relay, told = self.opened(name="fix-login", base="head")
        self.assertEqual(told["change"], "opened")
        self.assertTrue(self.is_relays(path, relay))
        self.assertTrue(os.path.isfile(os.path.join(path, "work.txt")))

    def test_one_git_never_finished_is_made_anew(self):
        path = self.worktree(self.root, "fix-login")
        os.unlink(self.git(path, "rev-parse", "--path-format=absolute", "--git-path", "index"))
        os.unlink(os.path.join(path, "README.md"))
        self.left_by_a_stop(path)
        self.assertEqual(self.opened(name="fix-login", base="head")[2]["change"], "created")
        self.assertEqual(self.git(path, "status", "--porcelain"), "")

    def test_one_another_is_making_is_not_begun_in(self):
        self.commit(self.root, ".gitattributes", "*.odd filter=odd\n")
        self.commit(self.root, "a.odd")
        self.git(self.root, "config", "filter.odd.smudge", "sleep 2; cat")
        first = self.begin(name="fix-login")
        self.assertTrue(self.until(lambda: os.path.exists(os.path.join(self.tree(), ".git"))))
        self.assertEqual(self.refused(name="fix-login"), ("taken", None))
        self.assertEqual(first.wait_type("worktree_opened")["change"], "created")
        self.assertEqual(self.git(self.tree(), "status", "--porcelain"), "")


@has_proc
class ClosingTest(TreeTest):
    def close_with(self, relay, **command):
        """The tab closes: the app's last command, then the end of the relay's input."""
        relay.write({"requestId": "w-1", "wait": True, **command})
        self.close(relay)
        return json.loads(relay.lines[-1])

    def test_a_clean_one_goes_with_the_tab(self):
        _, relay, told = self.opened(name="fix-login", base="head")
        gone = self.close_with(relay, type="worktree_remove", path=told["path"], force=False)
        self.assertEqual((gone["ok"], gone["reason"], gone["isBranchDeleted"]), (True, "", True))
        self.assertFalse(os.path.exists(told["path"]))
        self.assertEqual(self.branches(), ["main"])

    def test_work_in_it_is_not_lost_without_a_word(self):
        _, relay, told = self.opened(name="fix-login", base="head")
        self.write(told["path"], "work.txt")
        kept = self.close_with(relay, type="worktree_remove", path=told["path"], force=False)
        self.assertEqual((kept["ok"], kept["reason"]), (False, "dirty"))
        self.assertTrue(os.path.isfile(os.path.join(told["path"], "work.txt")))
        self.assertIsNone(self.lock_of(told["path"]))

    def test_a_command_that_still_runs_there_keeps_it(self):
        source = quicker(SOURCE, "GONE_TIMEOUT_S", 0.5)
        server = self.serve()
        relay = self.run_relay(source, cwd=self.root, worktree={"name": "fix-login"})
        path = relay.wait_type("worktree_opened")["path"]
        server.greet()
        left = subprocess.Popen(["sleep", "60"], cwd=path)
        self.addCleanup(left.wait)
        self.addCleanup(left.kill)
        kept = self.close_with(relay, type="worktree_remove", path=path, force=True)
        self.assertEqual((kept["ok"], kept["reason"]), (False, "busy"))
        self.assertTrue(os.path.isdir(path))

    def test_one_that_is_kept_is_let_go(self):
        _, relay, told = self.opened(name="fix-login", base="head")
        self.assertIs(self.close_with(relay, type="worktree_release", path=told["path"])["ok"], True)
        self.assertIsNone(self.lock_of(told["path"]))
        self.assertTrue(os.path.isdir(told["path"]))


@has_proc
class TakenUpTest(TreeTest):
    def take_up(self, cwd, folder=None, method="thread/resume"):
        server = self.serve()
        relay = self.run_relay(cwd=folder or self.root)
        server.greet()
        relay.wait_type("ready")
        relay.write({"id": "a-1", "method": method, "params": {"threadId": "t"}})
        while json.loads(server.read()).get("id") != "a-1":
            pass
        server.write({"id": "a-1", "result": {"cwd": cwd, "thread": {"id": "t"}}})
        relay.wait(lambda message: message.get("id") == "a-1")
        return relay

    def test_it_goes_back_to_the_worktree_the_conversation_is_in(self):
        for index, method in enumerate(("thread/resume", "thread/fork")):
            with self.subTest(method=method):
                path = self.worktree(self.root, f"tree-{index}")
                relay = self.take_up(path, method=method)
                self.assertTrue(self.until(lambda path=path, relay=relay: self.is_relays(path, relay)))
                self.assertEqual(self.where(relay), path)
                self.close(relay)
                self.assertIsNone(self.lock_of(path))
                os.unlink(os.path.join(self.home, ".codex/app-server-control/app-server-control.sock"))

    def test_the_apps_hears_first_that_the_folder_is_gone(self):
        relay = self.take_up(self.tree())
        self.assertEqual([json.loads(line).get("type") for line in relay.lines], ["ready", "folder_gone", None])
        self.assertEqual(self.where(relay), self.root)

    def test_a_folder_that_is_no_worktree_is_not_held(self):
        relay = self.take_up(self.scratch)
        self.assertEqual([json.loads(line).get("type") for line in relay.lines], ["ready", None])
        self.assertEqual(self.where(relay), self.root)

    def test_a_tab_opened_in_the_worktree_itself_takes_no_lock(self):
        path = self.worktree(self.root, "fix-login")
        relay = self.take_up(path, folder=path)
        time.sleep(0.5)
        self.assertEqual(self.where(relay), path)
        self.assertIsNone(self.lock_of(path))


if __name__ == "__main__":
    unittest.main()
