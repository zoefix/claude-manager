"""Exercises account MCP management through real isolated Python subprocesses."""

import hashlib
import json
import os
from pathlib import Path
import shutil
import stat
import subprocess
import sys
import tempfile
import time
import unittest


ASSETS = Path(sys.argv.pop(1)).resolve()
HELPER = ASSETS / "cm-mcp-account"
SYNC = ASSETS / "cm-mcp-sync"
FILES = ASSETS / "cm-mcp-files"
SECRET = "private-test-value-never-export"


def encode(value):
    return (json.dumps(value, sort_keys=True, separators=(",", ":"), ensure_ascii=False,
                       allow_nan=False) + "\n").encode()


def digest(value):
    return hashlib.sha256(encode(value)).hexdigest()


class AccountTests(unittest.TestCase):
    def setUp(self):
        self.scratch = tempfile.TemporaryDirectory()
        self.home = Path(self.scratch.name).resolve()
        self.config = self.home / ".claude.json"
        self.cache = self.home / ".cache/cm-mcp"
        self.env = {**os.environ, "HOME": str(self.home)}
        self.env.pop("CLAUDE_CONFIG_DIR", None)

    def tearDown(self):
        self.scratch.cleanup()

    def write(self, value, path=None):
        path = path or self.config
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(encode(value))

    def request(self, operation="scan", projects=None, **fields):
        return {"version": 1, "operation": operation, "projects": projects or [], **fields}

    def process(self, request, code=None):
        arguments = ["python3", "-I", str(HELPER)] if code is None else ["python3", "-I", "-c", code, str(HELPER)]
        body = request if isinstance(request, bytes) else encode(request)
        result = subprocess.run(arguments, input=body, capture_output=True, env=self.env, timeout=12)
        self.assertEqual(result.returncode, 0, "helper subprocess failed")
        self.assertFalse(result.stderr, "helper printed an error containing untrusted data")
        self.assertNotIn(SECRET.encode(), result.stdout)
        return json.loads(result.stdout)

    def scan(self, projects=None):
        return self.process(self.request(projects=projects))

    def session(self, cwd, local):
        folders = [str(cwd), *(str(path) for path in cwd.parents if str(path) != "/")]
        return self.process(self.request("session", folders, local=str(local)))

    def assert_session_sees_what_the_scan_does(self, cwd, local):
        """The rows of a whole scan that apply to a session in `cwd`, and no other."""
        above = {str(cwd), *map(str, cwd.parents)}
        rows = [row for row in self.scan([str(local)])["servers"]
                if row["scope"] == "user" or row["scope"] == "local" and row["path"] == str(local)
                or row["scope"] == "project" and row["path"] in above]
        seen = self.session(cwd, local)
        self.assertTrue(seen["complete"])
        self.assertEqual(seen["servers"], rows)
        return {(row["scope"], row["name"], row["enabled"]) for row in rows}

    def mutate(self, row, operation="setEnabled", enabled=False, **fields):
        target = {key: row[key] for key in ("scope", "path", "name")}
        request = self.request(operation, target=target, key=row["key"], fingerprint=row["fingerprint"], **fields)
        if operation == "setEnabled":
            request["enabled"] = enabled
        return self.process(request)

    def registration(self, servers, projects=None):
        result = subprocess.run(["python3", "-I", str(SYNC)],
                                input=encode({"version": 1, "mcpServers": servers, "projects": projects or {}}),
                                capture_output=True, env=self.env, timeout=10)
        self.assertEqual(result.returncode, 0)
        self.assertFalse(result.stderr)
        return json.loads(result.stdout)

    def test_scopes_private_projects_and_secret_redaction(self):
        project = self.home / "work/new/private-project"
        self.write({"mcpServers": {"same": {"command": "npx", "args": [SECRET], "env": {"TOKEN": SECRET}}},
                    "projects": {str(project): {"mcpServers": {"same": {"type": "sse",
                        "url": "https://user:" + SECRET + "@example.test:443/private/" + SECRET + "?token=" + SECRET + "#" + SECRET,
                        "headers": {"Authorization": SECRET}}}, "approvedMcpServers": ["same"]}}})
        self.write({"mcpServers": {"same": {"type": "http", "url": "https://private.test/mcp?token=" + SECRET}}},
                   project / ".mcp.json")
        result = self.scan()
        self.assertTrue(result["complete"])
        rows = result["servers"]
        self.assertEqual(len(rows), 3)
        self.assertEqual({row["scope"] for row in rows}, {"user", "local", "project"})
        self.assertEqual(len({row["key"] for row in rows}), 3)
        user = next(row for row in rows if row["scope"] == "user")
        self.assertEqual(user["transport"], {"stdio": {"command": "npx", "args": ["<stored in VM>"], "envNames": ["TOKEN"]}})
        local = next(row for row in rows if row["scope"] == "local")
        self.assertEqual(local["transport"]["sse"], {"url": "https://example.test:443", "headerNames": ["Authorization"]})
        self.assertEqual(user["fingerprint"], digest({"command": "npx", "args": [SECRET], "env": {"TOKEN": SECRET}}))
        self.assertEqual(user["key"], hashlib.sha256(b"user\0\0same").hexdigest())

    def files(self):
        result = subprocess.run(["python3", "-IS", str(FILES)], capture_output=True,
                                env=self.env, timeout=10)
        self.assertEqual(result.returncode, 0)
        self.assertFalse(result.stderr)
        lines = result.stdout.decode()
        self.assertTrue(lines.endswith("\n"))
        # The host hashes the lines without the last newline.
        return hashlib.sha256(lines[:-1].encode()).hexdigest()

    def test_registration_scan_and_check_name_the_same_files_until_one_changes(self):
        servers = {"host": {"command": "cm-mcp", "args": ["connect"]}}
        written = self.registration(servers)["files"]
        self.assertRegex(written, "^[0-9a-f]{64}$")
        self.assertEqual(self.scan()["files"], written)
        self.assertEqual(self.files(), written)
        self.assertEqual(self.registration(servers)["files"], written, "nothing to write again")
        value = json.loads(self.config.read_bytes())
        value["numStartups"] = 2
        self.write(value)
        edited = self.scan()["files"]
        self.assertNotEqual(edited, written)
        self.assertEqual(self.files(), edited)
        self.assertEqual(self.registration(servers)["files"], edited, "the edit kept the entry")
        (self.cache / "registration.json").unlink()
        self.assertNotEqual(self.files(), edited)
        self.assertEqual(self.files(), self.scan()["files"])

    def test_the_check_follows_a_custom_config_folder(self):
        custom = self.home / "custom-config"
        custom.mkdir()
        self.env["CLAUDE_CONFIG_DIR"] = str(custom)
        self.write({"theme": "dark"}, custom / ".claude.json")
        self.assertEqual(self.files(), self.scan()["files"])
        self.write({"theme": "light"}, custom / ".claude.json")
        self.assertEqual(self.files(), self.scan()["files"])

    def test_host_owned_is_excluded_but_external_edit_becomes_account_owned(self):
        self.registration({"host": {"command": "cm-mcp", "args": ["connect"]}})
        self.assertEqual(self.scan()["servers"], [])
        value = json.loads(self.config.read_bytes())
        value["mcpServers"]["host"]["command"] = "guest-tool"
        self.write(value)
        self.assertEqual(self.scan()["servers"][0]["transport"]["stdio"]["command"], "guest-tool")

    def test_a_session_gets_its_own_scopes_without_a_walk(self):
        repo = self.home / "work/repo"
        cwd = repo / "app"
        self.write({"mcpServers": {"user": {"command": "a"}},
                    "projects": {str(repo): {"mcpServers": {"local": {"command": "b"}},
                                             "disabledMcpServers": ["off"]},
                                 str(cwd): {"mcpServers": {"of-another-place": {"command": "c"}}}, "/": {}}})
        for folder, names in ((repo, ("above", "off")), (cwd, ("here",)), (cwd / "below", ("under",)),
                              (repo / "beside", ("next",))):
            self.write({"mcpServers": {name: {"command": name} for name in names}}, folder / ".mcp.json")
        # Too deep for a whole scan to finish.
        (cwd / "/".join("n" * 12)).mkdir(parents=True)
        self.assertFalse(self.scan([str(repo)])["complete"])
        self.assertEqual(self.assert_session_sees_what_the_scan_does(cwd, repo),
                         {("user", "user", True), ("local", "local", True), ("project", "above", True),
                          ("project", "off", False), ("project", "here", True)})

    def test_a_session_keeps_the_names_of_what_is_turned_off_and_saves_nothing(self):
        repo = self.home / "work/repo"
        self.write({"mcpServers": {"user": {"command": "a"}},
                    "projects": {str(repo): {"mcpServers": {"local": {"command": "b"}}}}})
        self.write({"mcpServers": {name: {"command": name} for name in ("project", "removed")}},
                   repo / ".mcp.json")
        for row in self.scan([str(repo)])["servers"]:
            self.mutate(row, "remove" if row["name"] == "removed" else "setEnabled")
        self.assertEqual(self.assert_session_sees_what_the_scan_does(repo, repo),
                         {("user", "user", False), ("local", "local", False), ("project", "project", False)})
        self.write({"mcpServers": {"user": {"command": "back"}}})
        state = (self.cache / "account.json").read_bytes()
        self.assertIn(("user", "user", True), {(row["scope"], row["name"], row["enabled"])
                                               for row in self.session(repo, repo)["servers"]})
        self.assertEqual((self.cache / "account.json").read_bytes(), state)

    def test_a_session_does_not_take_this_computers_servers_for_linuxs_own(self):
        repo = self.home / "work/repo"
        self.write({"mcpServers": {"shared": {"command": "a"}, "own": {"command": "b"}}}, repo / ".mcp.json")
        self.registration({"host": {"command": "cm-mcp"}},
                          {str(repo): {"mcpServers": {"shared": {"command": "cm-mcp"}}}})
        self.assertEqual(self.assert_session_sees_what_the_scan_does(repo, repo), {("project", "own", True)})

    def test_a_session_names_the_folder_of_its_local_scope(self):
        folders = ["/work/app", "/work"]
        for request in (self.request("session", folders), self.request("session", folders, local="/other"),
                        self.request("session", folders, local=None), self.request("scan", folders, local="/work")):
            self.assertEqual(self.process(request)["error"], "invalid")

    def test_external_add_modify_delete_are_reflected(self):
        self.write({"mcpServers": {"first": {"command": "one"}}})
        first = self.scan()["servers"][0]
        self.write({"mcpServers": {"first": {"command": "two"}, "new": {"command": "new"}}})
        changed = self.scan()["servers"]
        self.assertEqual(len(changed), 2)
        second = next(row for row in changed if row["name"] == "first")
        self.assertEqual(first["key"], second["key"])
        self.assertNotEqual(first["fingerprint"], second["fingerprint"])
        self.write({"mcpServers": {}})
        self.assertEqual(self.scan()["servers"], [])

    def test_disable_enable_preserves_original_and_unrelated_fields(self):
        entry = {"command": "npx", "args": [SECRET], "env": {"TOKEN": SECRET}, "extension": {"keep": True}}
        self.write({"mcpServers": {"a": entry, "b": {"command": "other"}}, "theme": "dark"})
        row = next(row for row in self.scan()["servers"] if row["name"] == "a")
        result = self.mutate(row)
        self.assertTrue(result["applied"])
        disabled = next(row for row in result["servers"] if row["name"] == "a")
        self.assertFalse(disabled["enabled"])
        self.assertNotIn("a", json.loads(self.config.read_bytes())["mcpServers"])
        self.assertEqual(json.loads((self.cache / "account.json").read_bytes())["disabled"][row["key"]]["entry"], entry)
        for path, mode in ((self.cache, 0o700), (self.cache / "account.json", 0o600), (self.config, 0o600)):
            self.assertEqual(stat.S_IMODE(path.stat().st_mode), mode)
        restarted = self.scan()
        self.assertEqual(next(row for row in restarted["servers"] if row["name"] == "a"), disabled)
        enabled = self.mutate(disabled, enabled=True)
        self.assertTrue(next(row for row in enabled["servers"] if row["name"] == "a")["enabled"])
        self.assertEqual(json.loads(self.config.read_bytes()), {"mcpServers": {"a": entry, "b": {"command": "other"}}, "theme": "dark"})

    def test_project_and_local_mutations_do_not_approve_or_remove_other_scopes(self):
        project = self.home / "project"
        self.write({"projects": {str(project): {"mcpServers": {"same": {"command": "local"}},
                    "hasTrustDialogAccepted": False, "enabledMcpjsonServers": ["existing"]}},
                    "mcpServers": {"same": {"command": "user"}}})
        self.write({"mcpServers": {"same": {"command": "project"}}, "other": "preserved"}, project / ".mcp.json")
        rows = self.scan()["servers"]
        local = next(row for row in rows if row["scope"] == "local")
        self.mutate(local, "remove")
        rows = self.scan()["servers"]
        self.assertEqual({row["scope"] for row in rows}, {"user", "project"})
        self.assertEqual(json.loads(self.config.read_bytes())["projects"][str(project)]["enabledMcpjsonServers"], ["existing"])
        project_row = next(row for row in rows if row["scope"] == "project")
        original = (project / ".mcp.json").read_bytes()
        disabled = self.mutate(project_row)["servers"]
        self.assertEqual((project / ".mcp.json").read_bytes(), original)
        self.assertEqual(json.loads(self.config.read_bytes())["projects"][str(project)]["disabledMcpServers"], ["same"])
        disabled_project = next(row for row in disabled if row["scope"] == "project")
        self.mutate(disabled_project, enabled=True)
        self.assertFalse(json.loads(self.config.read_bytes())["projects"][str(project)]["hasTrustDialogAccepted"])

    def test_host_cannot_replace_a_disabled_account_entry(self):
        project = self.home / "project"
        self.write({"mcpServers": {"same": {"command": "guest"}}, "projects": {str(project): {
            "mcpServers": {"local-same": {"command": "guest-local"}}}}})
        self.write({"mcpServers": {"project-same": {"command": "guest-project"}}}, project / ".mcp.json")
        for row in self.scan()["servers"]:
            self.mutate(row)
        self.registration({"same": {"command": "host"}}, {str(project): {"mcpServers": {
            "local-same": {"command": "host-local"}, "project-same": {"command": "host-project"}}}})
        config = json.loads(self.config.read_bytes())
        self.assertEqual(config["mcpServers"], {})
        self.assertEqual(config["projects"][str(project)]["mcpServers"], {})
        self.assertEqual(len(self.scan()["servers"]), 3)
        self.assertTrue(all(not row["enabled"] for row in self.scan()["servers"]))

    def test_external_readd_takes_precedence_over_disabled_backup(self):
        self.write({"mcpServers": {"tool": {"command": "first"}}})
        self.mutate(self.scan()["servers"][0])
        self.write({"mcpServers": {"tool": {"command": "external"}}})
        row = self.scan()["servers"][0]
        self.assertTrue(row["enabled"])
        self.assertEqual(row["transport"]["stdio"]["command"], "external")
        self.assertEqual(json.loads((self.cache / "account.json").read_bytes())["disabled"], {})

    def test_old_fingerprint_and_tampered_keys_cannot_mutate(self):
        self.write({"mcpServers": {"tool": {"command": "first"}}})
        old = self.scan()["servers"][0]
        self.write({"mcpServers": {"tool": {"command": "external"}}})
        self.assertEqual(self.mutate(old), {"version": 1, "ok": False, "error": "changed"})
        old["key"] = "0" * 64
        self.assertEqual(self.mutate(old)["error"], "invalid")
        self.assertEqual(json.loads(self.config.read_bytes())["mcpServers"]["tool"]["command"], "external")

    def test_concurrent_file_change_after_scan_is_rejected(self):
        self.write({"mcpServers": {"tool": {"command": "first"}}})
        row = self.scan()["servers"][0]
        request = self.request("remove", target={key: row[key] for key in ("scope", "path", "name")},
                               key=row["key"], fingerprint=row["fingerprint"])
        code = '''import json,runpy,sys,os
module=runpy.run_path(sys.argv[1],run_name="account_test")
cls=module["Account"]; original=cls.scan
changed=False
def race(self):
 global changed
 result=original(self)
 if not changed:
  changed=True
  with open(self.config_path,"w") as output: json.dump({"mcpServers":{"tool":{"command":"external"}}},output)
 return result
cls.scan=race
try: result=module["handle"](json.load(sys.stdin))
except module["Failure"] as error: result={"error":error.code}
print(json.dumps(result))'''
        self.assertEqual(self.process(request, code)["error"], "changed")
        self.assertEqual(json.loads(self.config.read_bytes())["mcpServers"]["tool"]["command"], "external")

    def test_symlinks_hardlinks_and_fifo_are_rejected_without_hanging(self):
        outside = self.home / "outside.json"
        self.write({"mcpServers": {"secret": {"command": SECRET}}}, outside)
        self.config.symlink_to(outside)
        result = self.scan()
        self.assertFalse(result["complete"])
        self.assertEqual(result["servers"], [])
        self.config.unlink()
        os.link(outside, self.config)
        self.assertFalse(self.scan()["complete"])
        self.config.unlink()
        os.mkfifo(self.config)
        before = time.monotonic()
        self.assertFalse(self.scan()["complete"])
        self.assertLess(time.monotonic() - before, 2)
        self.config.unlink()
        self.config.parent.joinpath("linked").symlink_to(self.home, target_is_directory=True)
        self.assertEqual(self.scan()["servers"], [])

    def test_symlinked_cache_and_project_paths_are_unsafe(self):
        outside = self.home / "outside"
        outside.mkdir()
        (self.home / ".cache").symlink_to(outside, target_is_directory=True)
        self.assertEqual(self.scan()["error"], "unsafe")
        (self.home / ".cache").unlink()
        (self.home / "alias").symlink_to(outside, target_is_directory=True)
        self.write({"mcpServers": {"hidden": {"command": "tool"}}}, outside / ".mcp.json")
        scan = self.scan([str(self.home / "alias")])
        self.assertFalse(scan["complete"])
        self.assertEqual(len(scan["servers"]), 1)
        self.assertEqual(scan["servers"][0]["path"], str(outside))

    def test_limits_and_malformed_input_are_bounded(self):
        self.assertEqual(self.process(b"[invalid")["error"], "invalid")
        self.assertEqual(self.process(b"x" * (4 * 1024 * 1024 + 1))["error"], "tooLarge")
        self.assertEqual(self.process(self.request(projects=["/"]))["error"], "invalid")
        self.assertEqual(self.process(self.request(projects=[str(self.home) + "/../other"]))["error"], "invalid")
        self.config.write_bytes(b" " * (8 * 1024 * 1024 + 1))
        self.assertFalse(self.scan()["complete"])
        self.write({"mcpServers": {str(i): {"command": "tool"} for i in range(4100)}})
        result = self.scan()
        self.assertFalse(result["complete"])
        self.assertEqual(len(result["servers"]), 4096)

    def test_custom_config_and_explicit_outside_project(self):
        custom = self.home / "custom"
        custom.mkdir()
        self.env["CLAUDE_CONFIG_DIR"] = str(custom)
        self.write({"mcpServers": {"custom": {"command": "custom"}}}, custom / ".claude.json")
        with tempfile.TemporaryDirectory() as temporary:
            outside = Path(temporary).resolve()
            self.write({"mcpServers": {"outside": {"command": "outside"}}}, outside / ".mcp.json")
            rows = self.scan([str(outside)])["servers"]
            self.assertEqual({row["name"] for row in rows}, {"custom", "outside"})
            self.assertEqual(self.mutate(next(row for row in rows if row["name"] == "custom"))["applied"], True)
            self.assertFalse(self.config.exists())

    def test_reply_budget_and_many_arguments_stay_bounded(self):
        environment = {"VARIABLE_" + str(i) + "_" + "x" * 230: SECRET for i in range(128)}
        self.write({"mcpServers": {str(i): {"command": "tool", "args": [SECRET] * 2000,
                                          "env": environment} for i in range(80)}})
        result = self.scan()
        self.assertTrue(result["complete"])
        self.assertTrue(all(row["transport"]["stdio"]["args"] == ["<stored in VM>"] for row in result["servers"]))
        self.write({"mcpServers": {str(i): {"command": "tool", "env": environment} for i in range(200)}})
        result = self.scan()
        self.assertFalse(result["complete"])
        self.assertGreater(len(result["servers"]), 0)
        self.assertLess(len(result["servers"]), 200)
        self.assertLess(len(encode(result)), 4 * 1024 * 1024)

    def test_depth_and_directory_count_exhaustion_are_incomplete(self):
        nested = self.home
        for index in range(12):
            nested = nested / ("nested-" + str(index))
            nested.mkdir()
        self.write({"mcpServers": {"deep": {"command": "tool"}}}, nested / ".mcp.json")
        result = self.scan()
        self.assertFalse(result["complete"])
        self.assertEqual(result["servers"], [])
        result = self.scan([str(nested)])
        self.assertEqual(result["servers"][0]["name"], "deep")
        for index in range(4100):
            (self.home / ("many-" + str(index))).mkdir()
        before = time.monotonic()
        self.assertFalse(self.scan()["complete"])
        self.assertLess(time.monotonic() - before, 5)

    def test_full_root_hints_do_not_hide_local_entries_or_new_private_projects(self):
        projects = {str(self.home / ("known-" + str(index))): {
            "mcpServers": {"local-" + str(index): {"command": "tool"}}} for index in range(513)}
        self.write({"projects": projects})
        private = self.home / "new-private"
        self.write({"mcpServers": {"private": {"command": "tool"}}}, private / ".mcp.json")
        hints = [str(self.home / ("hint-" + str(index))) for index in range(512)]
        result = self.scan(hints)
        self.assertFalse(result["complete"])
        self.assertEqual(sum(row["scope"] == "local" for row in result["servers"]), 513)
        self.assertTrue(any(row["name"] == "private" for row in result["servers"]))

    def test_interrupted_before_config_commit_leaves_original_enabled(self):
        self.write({"mcpServers": {"tool": {"command": "original", "env": {"TOKEN": SECRET}}}})
        row = self.scan()["servers"][0]
        request = self.request("setEnabled", target={key: row[key] for key in ("scope", "path", "name")},
                               key=row["key"], fingerprint=row["fingerprint"], enabled=False)
        code = '''import json,os,runpy,sys
module=runpy.run_path(sys.argv[1],run_name="account_test")
sync=module["sync"]; original=sync.atomic_write
def crash(folder,name,data,check):
 if name==".claude.json": os._exit(0)
 return original(folder,name,data,check)
sync.atomic_write=crash
module["handle"](json.load(sys.stdin))'''
        result = subprocess.run(["python3", "-I", "-c", code, str(HELPER)], input=encode(request),
                                capture_output=True, env=self.env, timeout=10)
        self.assertEqual(result.returncode, 0)
        self.assertFalse(result.stdout)
        self.assertFalse(result.stderr)
        self.assertTrue((self.cache / "account-journal.json").exists())
        recovered = self.scan()
        self.assertTrue(recovered["servers"][0]["enabled"])
        self.assertFalse((self.cache / "account-journal.json").exists())
        self.assertEqual(json.loads(self.config.read_bytes())["mcpServers"]["tool"]["env"]["TOKEN"], SECRET)

    def test_external_project_removal_discards_inventory_without_recreating_directory(self):
        project = self.home / "private"
        self.write({"mcpServers": {"tool": {"command": "original"}}}, project / ".mcp.json")
        disabled = self.mutate(self.scan()["servers"][0])["servers"][0]
        shutil.rmtree(project)
        self.assertEqual(self.scan()["servers"], [])
        self.assertEqual(self.mutate(disabled, "remove")["error"], "notFound")
        self.assertFalse(project.exists())

    def test_project_remove_is_private_and_external_edits_resurface_disabled(self):
        project = self.home / "shared-project"
        self.write({"mcpServers": {"tool": {"command": "original", "env": {"TOKEN": SECRET}}}},
                   project / ".mcp.json")
        original = (project / ".mcp.json").read_bytes()
        row = self.scan()["servers"][0]
        result = self.mutate(row, "remove")
        self.assertTrue(result["applied"])
        self.assertEqual(result["servers"], [])
        self.assertEqual(self.scan()["servers"], [])
        self.assertEqual((project / ".mcp.json").read_bytes(), original)
        self.assertFalse((project / ".claude").exists())
        self.assertEqual(json.loads(self.config.read_bytes())["projects"][str(project)]["disabledMcpServers"], ["tool"])
        self.write({"mcpServers": {"tool": {"command": "changed", "env": {"TOKEN": SECRET}}}},
                   project / ".mcp.json")
        rows = self.scan()["servers"]
        self.assertEqual(len(rows), 1)
        self.assertFalse(rows[0]["enabled"])
        self.assertEqual(rows[0]["transport"]["stdio"]["command"], "changed")
        self.mutate(rows[0], enabled=True)
        self.assertEqual(json.loads(self.config.read_bytes())["projects"][str(project)]["disabledMcpServers"], [])
        self.assertEqual(json.loads((project / ".mcp.json").read_bytes())["mcpServers"]["tool"]["command"], "changed")

    def test_project_host_shadow_is_excluded_but_global_host_shadow_is_not(self):
        project = self.home / "project"
        self.write({"mcpServers": {"same": {"command": "native"}, "global-same": {"command": "native-global"}}},
                   project / ".mcp.json")
        self.registration({"global-same": {"command": "host-global"}}, {
            str(project): {"mcpServers": {"same": {"command": "host-project"}}}})
        rows = self.scan()["servers"]
        self.assertEqual([(row["scope"], row["name"]) for row in rows], [("project", "global-same")])
        config = json.loads(self.config.read_bytes())
        config["projects"][str(project)]["mcpServers"]["same"] = {"command": "changed-native-local"}
        self.write(config)
        self.assertEqual(len(self.scan()["servers"]), 3)

    def test_project_mutation_rejects_external_override_change_after_scan(self):
        project = self.home / "project"
        self.write({"mcpServers": {"tool": {"command": "original"}}}, project / ".mcp.json")
        self.write({"projects": {str(project): {"disabledMcpServers": ["unrelated"]}}})
        row = self.scan()["servers"][0]
        request = self.request("setEnabled", target={key: row[key] for key in ("scope", "path", "name")},
                               key=row["key"], fingerprint=row["fingerprint"], enabled=False)
        code = '''import json,runpy,sys
module=runpy.run_path(sys.argv[1],run_name="account_test")
cls=module["Account"]; original=cls.scan
def race(self,**kwargs):
 result=original(self,**kwargs)
 with open(self.config_path) as source: config=json.load(source)
 for project in config["projects"].values(): project["disabledMcpServers"].append("external")
 with open(self.config_path,"w") as output: json.dump(config,output)
 return result
cls.scan=race
try: result=module["handle"](json.load(sys.stdin))
except module["Failure"] as error: result={"error":error.code}
print(json.dumps(result))'''
        self.assertEqual(self.process(request, code)["error"], "changed")
        self.assertEqual(json.loads(self.config.read_bytes())["projects"][str(project)]["disabledMcpServers"], ["unrelated", "external"])

    def test_project_disable_and_remove_do_not_affect_another_account(self):
        with tempfile.TemporaryDirectory() as temporary:
            shared = Path(temporary).resolve()
            self.write({"mcpServers": {"tool": {"command": "shared"}}}, shared / ".mcp.json")
            original = (shared / ".mcp.json").read_bytes()
            initial = self.scan([str(shared)])["servers"][0]
            disabled = self.mutate(initial, projects=[str(shared)])["servers"][0]
            other_home = self.home / "other-account"
            other_home.mkdir()
            env = {**self.env, "HOME": str(other_home)}
            result = subprocess.run(["python3", "-I", str(HELPER)],
                                    input=encode(self.request(projects=[str(shared)])),
                                    capture_output=True, env=env, timeout=10)
            self.assertEqual(result.returncode, 0)
            other = json.loads(result.stdout)
            self.assertEqual(len(other["servers"]), 1)
            self.assertTrue(other["servers"][0]["enabled"])
            self.assertFalse((other_home / ".claude.json").exists())
            self.mutate(disabled, "remove", projects=[str(shared)])
            self.assertEqual((shared / ".mcp.json").read_bytes(), original)
            self.assertFalse((shared / ".claude").exists())
            self.assertFalse((other_home / ".claude.json").exists())

    def test_interrupted_commit_recovers_without_losing_entry(self):
        self.write({"mcpServers": {"tool": {"command": "original", "env": {"TOKEN": SECRET}}}, "theme": "dark"})
        row = self.scan()["servers"][0]
        request = self.request("setEnabled", target={key: row[key] for key in ("scope", "path", "name")},
                               key=row["key"], fingerprint=row["fingerprint"], enabled=False)
        code = '''import json,os,runpy,sys
module=runpy.run_path(sys.argv[1],run_name="account_test")
sync=module["sync"]; original=sync.atomic_write
def crash(folder,name,data,check):
 if name=="account.json": os._exit(0)
 return original(folder,name,data,check)
sync.atomic_write=crash
module["handle"](json.load(sys.stdin))'''
        result = subprocess.run(["python3", "-I", "-c", code, str(HELPER)], input=encode(request),
                                capture_output=True, env=self.env, timeout=10)
        self.assertEqual(result.returncode, 0)
        self.assertFalse(result.stdout)
        self.assertFalse(result.stderr)
        self.assertNotIn("tool", json.loads(self.config.read_bytes())["mcpServers"])
        self.assertTrue((self.cache / "account-journal.json").exists())
        recovered = self.scan()
        self.assertFalse(recovered["servers"][0]["enabled"])
        self.assertFalse((self.cache / "account-journal.json").exists())
        self.mutate(recovered["servers"][0], enabled=True)
        self.assertEqual(json.loads(self.config.read_bytes())["mcpServers"]["tool"]["env"]["TOKEN"], SECRET)

    def test_interrupted_commit_with_external_change_retains_backup(self):
        self.write({"mcpServers": {"tool": {"command": "original"}}})
        row = self.scan()["servers"][0]
        request = self.request("setEnabled", target={key: row[key] for key in ("scope", "path", "name")},
                               key=row["key"], fingerprint=row["fingerprint"], enabled=False)
        code = '''import json,os,runpy,sys
module=runpy.run_path(sys.argv[1],run_name="account_test")
sync=module["sync"]; original=sync.atomic_write
def crash(folder,name,data,check):
 if name=="account.json":
  with open(os.path.join(os.environ["HOME"],".claude.json"),"w") as output: json.dump({"theme":"external","mcpServers":{}},output)
  os._exit(0)
 return original(folder,name,data,check)
sync.atomic_write=crash
module["handle"](json.load(sys.stdin))'''
        result = subprocess.run(["python3", "-I", "-c", code, str(HELPER)], input=encode(request),
                                capture_output=True, env=self.env, timeout=10)
        self.assertEqual(result.returncode, 0)
        self.assertFalse(result.stderr)
        recovered = self.scan()
        self.assertFalse(recovered["servers"][0]["enabled"])
        self.assertEqual(json.loads(self.config.read_bytes())["theme"], "external")
        self.mutate(recovered["servers"][0], enabled=True)
        self.assertEqual(json.loads(self.config.read_bytes())["mcpServers"]["tool"]["command"], "original")



if __name__ == "__main__":
    unittest.main()
