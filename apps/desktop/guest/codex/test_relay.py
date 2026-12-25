"""Checks the relay as it runs: its program on its input, a made-up app-server on the socket.
Run: python3 -I test_relay.py

What the official app-server itself does with it is tried apart from these, against the real one.
"""

import base64
import json
import os
import subprocess
import time
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
for name in ("assemble.py", "fake_server.py", "running.py"):
    with open(os.path.join(HERE, name), encoding="utf-8") as source:
        exec(compile(source.read(), name, "exec"))  # noqa: S102

PNG = b"\x89PNG\r\n\x1a\n" + bytes(range(256))
MIB = 1024 * 1024


class HandshakeTest(RelayTest):
    def test_it_says_who_it_is_and_then_that_it_is_ready(self):
        server, relay = self.serve(), self.run_relay()
        asked = server.greet()
        self.assertEqual(asked["method"], "initialize")
        client = {"name": "claude_manager", "title": "Claude Manager", "version": "0.1.71"}
        self.assertEqual(asked["params"]["clientInfo"], client)
        capabilities = asked["params"]["capabilities"]
        self.assertIs(capabilities["experimentalApi"], True)
        self.assertEqual(capabilities["optOutNotificationMethods"], ["account/updated", "account/login/completed"])
        self.assertEqual(json.loads(server.read()), {"method": "initialized"})
        self.assertEqual(relay.wait_type("ready"), {"type": "ready", "version": "0.180.0", "home": "/home/u/.codex"})
        self.assertEqual(len(relay.lines), 1)

    def test_the_accounts_own_relay_hears_of_sign_ins(self):
        server, _ = self.serve(), self.run_relay(role="account")
        self.assertNotIn("optOutNotificationMethods", server.greet()["params"]["capabilities"])

    def test_what_the_server_says_first_comes_after_ready(self):
        server, relay = self.serve(), self.run_relay()
        server.accept()
        asked = json.loads(server.read())
        early = {"method": "remoteControl/status/changed", "params": {"status": "disabled"}}
        server.write(early)
        server.write({"id": asked["id"], "result": ANSWER})
        self.assertEqual(relay.wait(lambda message: "method" in message), early)
        self.assertEqual([json.loads(line).get("type") for line in relay.lines], ["ready", None])

    def test_a_server_that_starts_a_little_later_is_joined(self):
        relay = self.run_relay()
        time.sleep(0.6)
        self.serve().greet()
        relay.wait_type("ready")

    def test_without_a_server_it_says_so_and_ends(self):
        relay = self.run_relay(quicker(SOURCE, "JOIN_WAIT_S", 0.5))
        failed = {"type": "failed", "reason": "no_server", "message": "nobody listens"}
        self.assertEqual(relay.wait_type("failed"), failed)
        self.assertEqual(relay.end(), (0, b""))

    def test_a_server_that_says_no_is_told_from_none(self):
        for answer, kind in (
            (b"HTTP/1.1 403 Forbidden\r\ncontent-length: 6\r\n\r\nsecret", "HTTP 403"),
            (b"SSH-2.0-secret\r\n", "not a WebSocket"),
            (b"HTTP/1.1 101 Switching Protocols\r\nsec-websocket-accept: c2VjcmV0\r\n\r\n", "not a WebSocket"),
        ):
            with self.subTest(kind=kind, answer=answer[:16]):
                server, relay = self.serve(), self.run_relay()
                server.accept(answer)
                self.assertEqual(relay.wait_type("failed"), {"type": "failed", "reason": "refused", "message": kind})
                self.assertEqual(relay.end(), (0, b""))
                server.close()
                os.unlink(server.path)

    def test_a_handshake_that_fails_says_only_its_code(self):
        server, relay = self.serve(), self.run_relay()
        server.greet({"error": {"code": -32600, "message": "secret words"}})
        failed = {"type": "failed", "reason": "handshake", "message": "error -32600"}
        self.assertEqual(relay.wait_type("failed"), failed)
        self.assertEqual(relay.end(), (0, b""))

    def test_a_server_that_never_answers_is_given_up_on(self):
        server, relay = self.serve(), self.run_relay(quicker(SOURCE, "HANDSHAKE_TIMEOUT_S", 0.5))
        server.accept()
        failed = {"type": "failed", "reason": "handshake", "message": "closed"}
        self.assertEqual(relay.wait_type("failed"), failed)

    def test_a_folder_that_is_gone_fails_without_its_name(self):
        relay = self.run_relay(cwd=os.path.join(self.folder, "secret"))
        failed = {"type": "failed", "reason": "refused", "message": "FileNotFoundError"}
        self.assertEqual(relay.wait_type("failed"), failed)
        self.assertEqual(relay.end(), (1, b""))


class PassingOnTest(RelayTest):
    def test_what_the_app_says_before_there_is_a_server_waits_for_it(self):
        relay = self.run_relay()
        relay.write({"method": "early"})
        relay.write({"method": "a little later"})
        time.sleep(0.3)
        server = self.serve()
        server.greet()
        relay.write({"method": "last"})
        heard = [json.loads(server.read())["method"] for _ in range(4)]
        self.assertEqual(heard, ["initialized", "early", "a little later", "last"])

    def test_a_masked_frame_is_no_servers(self):
        server, relay = self.joined()
        server.connection.sendall(b"\x81\x82\x00\x00\x00\x00{}")
        relay.wait_type("closed")
        self.assertEqual(len(relay.lines), 2)

    def test_official_messages_go_through_as_they_are(self):
        server, relay = self.joined()
        said = '{"id":"a-1", "method":"turn/start","params":{"text":"héllo 😀","n":1.50}}'.encode()
        relay.write_raw(said)
        self.assertEqual(server.read(), said)
        answered = '{"id":"a-1","result":{"text":"wörld 😀", "n":2.50}}'.encode()
        server.write(answered)
        relay.wait(lambda message: message.get("id") == "a-1")
        self.assertEqual(relay.lines[-1], answered + b"\n")

    def test_the_apps_own_lines_never_reach_the_server(self):
        server, relay = self.joined()
        for line in (b'{"type":"unheard_of"}', b"not JSON", b"[1]", b"", b"[" * 100000):
            relay.write_raw(line)
        relay.write({"method": "last"})
        self.assertEqual(json.loads(server.read()), {"method": "last"})

    def test_a_line_that_is_not_as_it_should_be_does_not_end_it(self):
        server, relay = self.joined(images=os.path.join(self.folder, "codex-images", "one"))
        relay.write({**image("a", PNG), "media": ["image/png"]})
        # Such a folder is the server's to refuse.
        for folder in ("/a\0b", "/a\ud83d"):
            relay.write({"method": "thread/start", "params": {"cwd": folder}})
            self.assertEqual(json.loads(server.read())["params"], {"cwd": folder})
        relay.process.stdin.close()
        self.assertEqual(relay.end(), (0, b"relay: TypeError\n"))

    def test_a_message_in_pieces_is_one_line_and_a_ping_is_answered(self):
        server, relay = self.joined()
        server.write(b'{"method":\n"in', is_last=False)
        server.write(b"are you there", kind=9)
        server.write(b' pieces"}', kind=0)
        self.assertEqual(server.read_frame(), (10, b"are you there"))
        self.assertEqual(relay.wait(lambda message: "method" in message), {"method": "in pieces"})

    def test_what_is_no_message_does_not_end_it(self):
        server, relay = self.joined()
        server.write(b'"turn/started" and then nothing sensible')
        server.write(b'["turn/completed"]')
        server.write({"method": "turn/started", "params": None})
        server.write({"method": "still here"})
        with relay.changed:
            relay.changed.wait_for(lambda: len(relay.lines) == 5, 20)
        self.assertEqual(json.loads(relay.lines[-1]), {"method": "still here"})

    def test_five_megabytes_of_output_come_as_a_line_the_app_keeps(self):
        server, relay = self.joined()
        output = "0123456789" * (MIB // 2)
        server.write({"method": "item/completed", "params": {"item": {"id": "i", "aggregatedOutput": output}}})
        server.write({"method": "after"})
        relay.wait(lambda message: message.get("method") == "after")
        line = relay.lines[1]
        self.assertLessEqual(len(line), MIB + 1)
        message = json.loads(line)
        self.assertEqual(message["_cut"], [{"at": "/params/item/aggregatedOutput", "total": len(output)}])
        kept = message["params"]["item"]["aggregatedOutput"]
        self.assertEqual(kept, output[: 128 * 1024] + output[-64 * 1024 :])

    def test_ten_thousand_quick_lines_all_come_and_in_order(self):
        server, relay = self.joined()
        for index in range(10000):
            server.write(b'{"method":"item/commandExecution/outputDelta","params":{"delta":"%d"}}' % index)
        relay.wait(lambda message: message.get("params", {}).get("delta") == "9999")
        self.assertEqual([json.loads(line)["params"]["delta"] for line in relay.lines[1:]], [str(n) for n in range(10000)])

    def test_a_reader_that_falls_behind_does_not_hold_the_server_up(self):
        server = self.serve()
        relay = self.run_relay(is_read=False)
        server.greet()
        server.connection.settimeout(5)
        piece = b'{"method":"piece","params":"' + b"x" * (MIB // 2) + b'"}'
        for _ in range(60):
            server.write(piece)
        relay.start_reading()
        with relay.changed:
            relay.changed.wait_for(lambda: len(relay.lines) == 61, 20)
        self.assertEqual(len(relay.lines), 61)
        self.assertEqual({line for line in relay.lines[1:]}, {piece + b"\n"})


class EndingTest(RelayTest):
    def test_all_that_was_said_before_the_server_went_still_comes(self):
        server = self.serve()
        relay = self.run_relay(is_read=False)
        server.greet()
        for index in range(20):
            server.write({"method": "piece", "params": {"index": index, "text": "x" * (MIB // 2)}})
        server.hang_up()
        time.sleep(0.3)
        relay.start_reading()
        self.assertEqual(relay.end(), (0, b""))
        said = [json.loads(line) for line in relay.lines]
        self.assertEqual([each["params"]["index"] for each in said[1:-1]], list(range(20)))
        self.assertEqual(said[-1], {"type": "closed"})

    def test_a_server_that_goes_ends_it(self):
        server, relay = self.joined()
        server.hang_up()
        relay.wait_type("closed")
        self.assertEqual(relay.end(), (0, b""))
        self.assertEqual(json.loads(relay.lines[-1]), {"type": "closed"})

    def test_the_end_of_its_input_ends_it_quietly(self):
        server, relay = self.joined()
        relay.process.stdin.close()
        self.assertEqual(relay.end(), (0, b""))
        self.assertEqual(server.read_frame(), (8, b""))
        self.assertEqual(len(relay.lines), 1)

    def test_the_end_of_its_input_ends_it_while_it_waits_for_a_server(self):
        relay = self.run_relay()
        relay.process.stdin.close()
        self.assertEqual(relay.end(5), (0, b""))

    def test_a_line_that_waits_for_a_server_does_not_keep_it(self):
        relay = self.run_relay()
        relay.write({"id": "a-1", "method": "turn/start", "params": {"threadId": "t"}})
        relay.process.stdin.close()
        self.assertEqual(relay.end(5), (0, b""))

    def test_what_it_was_asked_last_is_answered_before_it_goes(self):
        """The official server drops what it was asked, the end of a command too, once the one who
        asked is gone."""
        server, relay = self.joined(source=quicker(SOURCE, "ANSWER_TIMEOUT_S", 60))
        for key in ("z-1", "z-2"):
            relay.write({"id": key, "method": "thread/backgroundTerminals/clean", "params": {"threadId": "t"}})
        relay.process.stdin.close()
        self.assertEqual([json.loads(server.read())["id"] for _ in range(2)], ["z-1", "z-2"])
        server.write({"id": "z-1", "result": {}})
        # The server's own question, with a number the app may have used too.
        server.write({"method": "item/commandExecution/requestApproval", "id": "z-2", "params": {}})
        time.sleep(0.3)
        self.assertIsNone(relay.process.poll())
        server.write({"error": {"code": -32600, "message": "no"}, "id": "z-2"})
        self.assertEqual(relay.end(), (0, b""))
        self.assertEqual([json.loads(line)["id"] for line in relay.lines[1:]], ["z-1", "z-2", "z-2"])

    def test_an_answer_that_never_comes_does_not_keep_it(self):
        server, relay = self.joined(source=quicker(SOURCE, "ANSWER_TIMEOUT_S", 0.3))
        relay.write({"id": "z-1", "method": "thread/backgroundTerminals/clean", "params": {"threadId": "t"}})
        relay.process.stdin.close()
        self.assertEqual(relay.end(10), (0, b""))

    def test_a_server_that_goes_before_it_answers_does_not_keep_it(self):
        server, relay = self.joined(source=quicker(SOURCE, "ANSWER_TIMEOUT_S", 60))
        relay.write({"id": "z-1", "method": "thread/backgroundTerminals/clean", "params": {"threadId": "t"}})
        relay.process.stdin.close()
        server.read()
        server.hang_up()
        self.assertEqual(relay.end(10), (0, b""))

    def test_what_an_app_that_no_longer_reads_said_last_still_counts(self):
        """The two ends of a channel that is closed do not go at the same moment."""
        server = self.serve()
        relay = self.run_relay(is_read=False)
        server.greet()
        server.read()
        relay.process.stdout.readline()
        relay.process.stdout.close()
        server.write({"method": "piece"})
        time.sleep(0.2)
        relay.write({"method": "last"})
        relay.process.stdin.close()
        self.assertEqual(json.loads(server.read()), {"method": "last"})
        self.assertEqual(relay.process.wait(10), 0)

    def test_an_app_that_stopped_reading_does_not_keep_it(self):
        source = quicker(quicker(SOURCE, "MAX_WAITING_BYTES", 1000), "FLUSH_TIMEOUT_S", 0.3)
        server = self.serve()
        relay = self.run_relay(source, is_read=False)
        server.greet()
        server.write({"method": "piece", "params": "x" * (MIB // 2)})
        server.hang_up()
        self.assertEqual(relay.process.wait(10), 0)

    def test_an_image_that_comes_as_it_ends_leaves_nothing(self):
        images = os.path.join(self.folder, "codex-images", "one")
        server = self.serve()
        relay = self.run_relay(images=images, is_read=False)
        server.greet()
        # More than the pipe holds: until somebody reads it, the relay cannot end.
        server.write({"method": "piece", "params": "x" * (MIB // 2)})
        relay.write(image("a", PNG))
        self.assertTrue(self.until(lambda: os.path.exists(os.path.join(images, "a.png"))))
        server.hang_up()
        self.assertTrue(self.until(lambda: not os.path.exists(images)))
        relay.write(image("b", PNG))
        self.assertFalse(self.until(lambda: os.path.exists(images), 0.3))
        relay.start_reading()
        self.assertEqual(relay.end(), (0, b""))
        self.assertFalse(os.path.exists(images))

    def test_an_error_nobody_expected_leaves_only_its_kind(self):
        source = altered(SOURCE, "target=relay.images.sweep", "target=lambda: {}['secret words']")
        _, relay = self.joined(source=source)
        relay.process.stdin.close()
        self.assertEqual(relay.end(), (0, b"relay: KeyError\n"))

    def test_a_signal_ends_it_whatever_its_main_thread_does(self):
        """That thread alone runs Python's handlers, and may sit in a read the signal did not cut
        short, as when it came a moment before."""
        blocked = "    signal.pthread_sigmask(signal.SIG_BLOCK, {signal.SIGTERM})\n    relay.listen()\n"
        _, relay = self.joined(source=altered(SOURCE, "    relay.listen()\n", blocked))
        relay.process.terminate()
        self.assertEqual(relay.end(10), (0, b""))

    def test_a_signal_ends_it_with_its_images_removed(self):
        _, relay = self.joined(images=os.path.join(self.folder, "codex-images", "one"))
        relay.write(image("a", PNG))
        path = relay.wait_type("image_stored")["path"]
        self.assertTrue(os.path.exists(path))
        relay.process.terminate()
        self.assertEqual(relay.end(), (0, b""))
        self.assertFalse(os.path.exists(os.path.dirname(path)))


def image(key, data, media="image/png", offset=0, is_last=True):
    text = base64.b64encode(data).decode()
    return {"type": "store_image", "id": key, "media": media, "data": text, "offset": offset, "isLast": is_last}


class OwnCommandsTest(RelayTest):
    def test_an_image_in_pieces_becomes_a_file(self):
        _, relay = self.joined(images="~/.cache/x/codex-images/one")
        relay.write(image("a", PNG[:100], is_last=False))
        relay.write(image("a", PNG[100:], offset=100))
        path = relay.wait_type("image_stored")["path"]
        self.assertEqual(path, os.path.join(self.home, ".cache/x/codex-images/one/a.png"))
        with open(path, "rb") as file:
            self.assertEqual(file.read(), PNG)
        self.assertEqual(os.stat(path).st_mode & 0o777, 0o600)
        self.assertEqual(os.stat(os.path.dirname(path)).st_mode & 0o777, 0o700)

    def test_what_is_no_image_is_refused(self):
        _, relay = self.joined(images=os.path.join(self.folder, "codex-images", "one"))
        relay.write(image("b", b"#!/bin/sh\n" * 9))
        failed = {"type": "image_failed", "id": "b", "reason": "content"}
        self.assertEqual(relay.wait_type("image_failed"), failed)

    def test_an_old_picture_comes_out_of_the_record_with_its_file_gone(self):
        conversation = "01a2a590-3581-7662-a77e-a94ff6f7a12d"
        path = "/home/me/.cache/cm/codex-images/one/img-1.png"
        url = "data:image/png;base64," + base64.b64encode(PNG).decode()
        said = [
            {"type": "input_text", "text": f'<image name=[Image #1] path="{path}">'},
            {"type": "input_image", "image_url": url},
        ]
        item = {"type": "UserMessage", "id": "m1", "content": [{"type": "local_image", "path": path}]}
        folder = os.path.join(self.home, ".codex/sessions/2026/12/24")
        os.makedirs(folder)
        with open(os.path.join(folder, f"rollout-2026-12-24T10-00-21-{conversation}.jsonl"), "w") as file:
            for payload in ({}, {"role": "user", "content": said}, {"item": item}):
                print(json.dumps({"payload": payload}, separators=(",", ":")), file=file)
        _, relay = self.joined()
        relay.write({"type": "read_image", "requestId": "p-1", "id": conversation, "ref": "img-1", "index": 0})
        end = relay.wait_type("history_image_end")
        self.assertEqual(end, {"type": "history_image_end", "requestId": "p-1", "chunks": 1, "mediaType": "image/png"})
        self.assertEqual(base64.b64decode(relay.wait_type("history_image_chunk")["data"]), PNG)
        relay.write({"type": "read_image", "requestId": "p-2", "id": conversation, "ref": "img-2", "index": 0})
        self.assertEqual(relay.wait_type("history_failed"), {"type": "history_failed", "requestId": "p-2"})

    def test_the_folders_files_repository_and_notes_are_answered(self):
        with open(os.path.join(self.folder, "notes.txt"), "w"):
            pass
        _, relay = self.joined()
        relay.write({"type": "list_files", "requestId": "f-1", "query": "note", "limit": 5})
        files = relay.wait(lambda message: message.get("requestId") == "f-1")
        self.assertEqual(files["type"], "files")
        self.assertIn("notes.txt", json.dumps(files))
        relay.write({"type": "repo_info", "requestId": "r-1"})
        self.assertEqual(relay.wait(lambda message: message.get("requestId") == "r-1")["type"], "repo_info")
        relay.write({"type": "notes_folder", "requestId": "n-1", "group": "g1"})
        notes = relay.wait(lambda message: message.get("requestId") == "n-1")
        self.assertEqual(notes["type"], "notes_folder")
        self.assertTrue(notes["path"].startswith(self.folder + "/"))

    @unittest.skipUnless(os.path.isdir("/proc/self"), "looks at the mounts of the running programs")
    def test_a_stopped_commands_empty_folders_go_and_the_persons_stays(self):
        server, relay = self.joined()
        # Made after the relay began and before it is told of the turn.
        os.mkdir(os.path.join(self.folder, ".codex"))
        relay.write({"id": "a-1", "method": "turn/start", "params": {"threadId": "t"}})
        server.read()
        server.write({"id": "a-1", "result": {}})
        for name in (".agents", ".aws", ".git"):
            os.mkdir(os.path.join(self.folder, name))
        server.write({"method": "turn/started", "params": {"threadId": "t"}})
        server.write({"method": "turn/completed", "params": {"threadId": "t"}})
        relay.wait(lambda message: message.get("method") == "turn/completed")
        relay.write({"type": "tidy"})
        self.assertTrue(self.until(lambda: self.dotted() == [".codex"]))
        relay.process.stdin.close()
        self.assertEqual(relay.end(), (0, b""))
        self.assertEqual(self.dotted(), [".codex"])

    @unittest.skipUnless(os.path.isdir("/proc/self"), "looks at the mounts of the running programs")
    def test_a_review_runs_commands_in_the_folder_as_a_turn_does(self):
        server, relay = self.joined()
        os.mkdir(os.path.join(self.folder, ".codex"))
        relay.write({"id": "a-1", "method": "review/start", "params": {"threadId": "t"}})
        server.read()
        for name in (".agents", ".aws", ".git"):
            os.mkdir(os.path.join(self.folder, name))
        server.write({"method": "turn/started", "params": {"threadId": "t"}})
        server.write({"method": "turn/completed", "params": {"threadId": "t"}})
        relay.wait(lambda message: message.get("method") == "turn/completed")
        relay.write({"type": "tidy"})
        self.assertTrue(self.until(lambda: self.dotted() == [".codex"]))

    @unittest.skipUnless(os.path.isdir("/proc/self"), "looks at the mounts of the running programs")
    def test_the_folder_a_request_names_is_the_one_tidied(self):
        server, relay = self.joined()
        methods = ("thread/start", "thread/resume", "thread/fork", "turn/start", "thread/settings/update")
        for index, method in enumerate(methods):
            with self.subTest(method=method):
                project, thread = os.path.join(self.folder, f"project-{index}"), {"threadId": f"t-{index}"}
                os.makedirs(os.path.join(project, ".codex"))
                relay.write({"method": method, "params": {"cwd": project}})
                server.read()
                for name in (".agents", ".aws", ".git"):
                    os.mkdir(os.path.join(project, name))
                server.write({"method": "turn/started", "params": thread})
                server.write({"method": "turn/completed", "params": thread})
                relay.wait(lambda message: message == {"method": "turn/completed", "params": thread})
                relay.write({"type": "tidy"})
                self.assertTrue(self.until(lambda: self.dotted(project) == [".codex"], 5))

    @unittest.skipUnless(os.path.isdir("/proc/self"), "looks at the mounts of the running programs")
    def test_it_tidies_as_it_ends_without_being_told(self):
        server, relay = self.joined()
        server.write({"method": "turn/started", "params": {"threadId": "t"}})
        relay.wait(lambda message: message.get("method") == "turn/started")
        for name in (".agents", ".aws", ".codex", ".git"):
            os.mkdir(os.path.join(self.folder, name))
        relay.process.stdin.close()
        self.assertEqual(relay.end(), (0, b""))
        self.assertEqual(self.dotted(), [])

    def test_a_worktrees_removal_is_seen_through_before_it_ends(self):
        tree = os.path.join(self.folder, ".claude", "worktrees", "one")
        environment = {name: value for name, value in os.environ.items() if not name.startswith("GIT_")}
        for arguments in (
            ("init", "--quiet"),
            ("commit", "--quiet", "--allow-empty", "-m", "first"),
            ("worktree", "add", "--quiet", "-b", "worktree-one", tree),
        ):
            git = ["git", "-C", self.folder, "-c", "user.name=Scratch", "-c", "user.email=scratch@example.invalid"]
            subprocess.run([*git, *arguments], check=True, env={**environment, "HOME": self.folder})
        _, relay = self.joined()
        relay.write({"type": "worktree_remove", "requestId": "w-1", "path": tree, "wait": True})
        relay.process.stdin.close()
        self.assertEqual(relay.end(), (0, b""))
        self.assertIs(json.loads(relay.lines[-1])["ok"], True)
        self.assertFalse(os.path.exists(tree))

    def test_they_are_answered_before_there_is_a_server(self):
        relay = self.run_relay()
        relay.write({"type": "repo_info", "requestId": "r-1"})
        relay.wait(lambda message: message.get("requestId") == "r-1")


if __name__ == "__main__":
    unittest.main()
