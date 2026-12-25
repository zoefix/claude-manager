"""Checks the relay's parts one by one: frames, lines cut to what the app keeps, images, and what a
killed sandbox leaves. Run: python3 -I test_parts.py"""

import ast
import base64
import builtins
import fcntl
import json
import os
import shutil
import symtable
import tempfile
import threading
import time
import unittest
from unittest import mock

HERE = os.path.dirname(os.path.abspath(__file__))
with open(os.path.join(HERE, "assemble.py"), encoding="utf-8") as source:
    exec(compile(source.read(), "assemble.py", "exec"))  # noqa: S102

PROGRAM = {"__name__": "combined"}
exec(compile(SOURCE, "combined", "exec"), PROGRAM)  # noqa: S102

MAX_LINE = PROGRAM["MAX_LINE"]
PNG = b"\x89PNG\r\n\x1a\n" + bytes(range(256))


def encoded(message):
    return json.dumps(message, ensure_ascii=False, separators=(",", ":")).encode()


def at(message, pointer):
    """What a JSON Pointer names."""
    for step in pointer.split("/")[1:]:
        step = step.replace("~1", "/").replace("~0", "~")
        message = message[int(step)] if isinstance(message, list) else message[step]
    return message


class ScratchTest(unittest.TestCase):
    def setUp(self):
        self.folder = os.path.realpath(tempfile.mkdtemp(dir="/tmp"))
        self.addCleanup(shutil.rmtree, self.folder)


class ProgramTest(unittest.TestCase):
    def test_every_name_it_uses_is_defined(self):
        """The shared files lean on ones that are not sent here."""
        top = symtable.symtable(SOURCE, "combined", "exec")
        known = {each.get_name() for each in top.get_symbols() if each.is_assigned() or each.is_imported()}
        known |= {each.get_name() for each in top.get_symbols() if each.is_namespace()}
        known |= set(dir(builtins))

        def missing(table):
            for each in table.get_symbols():
                if each.is_global() and each.is_referenced() and each.get_name() not in known:
                    yield each.get_name()
            for child in table.get_children():
                yield from missing(child)

        self.assertEqual(sorted(set(missing(top))), [])

    def test_no_file_redefines_anothers_name(self):
        """As one program, the later of two would silently take over."""
        owners = {}
        for name in FILES:
            with open(os.path.join(HERE, name), encoding="utf-8") as file:
                tree = ast.parse(file.read())
            for node in tree.body:
                targets = node.targets if isinstance(node, ast.Assign) else []
                names = [each.id for target in targets for each in ast.walk(target) if isinstance(each, ast.Name)]
                if isinstance(node, (ast.FunctionDef, ast.ClassDef)):
                    names.append(node.name)
                for each in names:
                    self.assertEqual(owners.setdefault(each, name), name, each)


class FitTest(unittest.TestCase):
    def cut(self, message, least=0):
        """The message as the app gets it; `least`: how much of the room it has to make use of."""
        line = PROGRAM["fit"](encoded(message))
        self.assertLessEqual(len(line), MAX_LINE)
        self.assertGreaterEqual(len(line), least * MAX_LINE)
        self.assertNotIn(b"\n", line)
        return json.loads(line)

    def test_a_line_that_fits_is_not_touched(self):
        message = encoded({"method": "x", "params": {"text": "y" * (MAX_LINE - 40)}})
        self.assertLessEqual(len(message), MAX_LINE)
        self.assertIs(PROGRAM["fit"](message), message)

    def test_a_newline_between_tokens_goes(self):
        self.assertEqual(PROGRAM["fit"](b'{"a":\n1}'), b'{"a": 1}')

    def test_a_long_text_keeps_its_start_and_its_end(self):
        text = "a" * 128 * 1024 + "b" * 2 * MAX_LINE + "c" * 64 * 1024
        cut = self.cut({"params": {"a/b~c": [0, {"text": text}]}})
        self.assertEqual(cut["_cut"], [{"at": "/params/a~1b~0c/1/text", "total": len(text)}])
        self.assertEqual(at(cut, cut["_cut"][0]["at"]), "a" * 128 * 1024 + "c" * 64 * 1024)

    def test_characters_that_take_more_room_than_one_byte_are_counted_as_written(self):
        # Escaped, a control character is six bytes; four for a face.
        for character in ("\x1b", "\U0001f600", "長"):
            with self.subTest(character=character):
                text = character * (2 * 1024 * 1024)
                cut = self.cut({"params": {"text": text}})
                self.assertEqual(cut["_cut"], [{"at": "/params/text", "total": len(text)}])
                self.assertEqual(set(cut["params"]["text"]), {character})
                self.assertGreater(len(cut["params"]["text"]), 90 * 1024)

    def test_many_middling_texts_are_all_cut_and_short_ones_stay(self):
        turns = [{"id": f"t{index}", "text": "x" * 100000} for index in range(60)]
        cut = self.cut({"id": "p-1", "result": {"data": turns}}, least=0.5)
        self.assertEqual([turn["id"] for turn in cut["result"]["data"]], [turn["id"] for turn in turns])
        self.assertEqual(len(cut["_cut"]), 60)
        self.assertEqual({each["total"] for each in cut["_cut"]}, {100000})

    def test_a_long_list_of_small_things_keeps_its_start_and_its_end(self):
        entries = [{"id": index, "text": "y" * 90} for index in range(20000)]
        cut = self.cut({"id": "p-1", "result": {"data": entries}})
        self.assertEqual(cut["_cut"], [{"at": "/result/data", "total": 20000}])
        kept = [each["id"] for each in cut["result"]["data"]]
        self.assertEqual(kept, [*range(500), *range(18500, 20000)])

    def test_what_cannot_be_cut_down_is_still_answered(self):
        """One object with nothing but names in it: no text and no list to shorten."""
        wide = {f"name-{index}": index for index in range(100000)}
        self.assertEqual(self.cut({"id": "p-1", "result": wide})["error"]["code"], -32000)
        for message in ({"method": "x", "params": wide}, {"id": "p-1", "method": "x", "params": wide}):
            self.assertEqual(self.cut(message), {"type": "dropped", "bytes": len(encoded(message))})

    def test_a_long_line_that_is_no_message_is_dropped_whole(self):
        for data in (b"x" * (MAX_LINE + 1), encoded(["y" * MAX_LINE]), b"[" * (MAX_LINE + 1)):
            dropped = {"type": "dropped", "bytes": len(data)}
            self.assertEqual(json.loads(PROGRAM["fit"](data)), dropped)

    def test_half_a_character_does_not_cost_the_line(self):
        self.assertEqual(json.loads(PROGRAM["encode"]({"text": "a\ud83d"})), {"text": "a?"})


class OutboxTest(unittest.TestCase):
    def test_what_is_put_goes_out_in_order_and_whole(self):
        written = []
        outbox = PROGRAM["Outbox"](written.append, lambda data: data + b"\n")
        for index in range(1000):
            outbox.put(b"%d" % index)
        self.assertTrue(outbox.drain(10))
        self.assertEqual(b"".join(written).split(), [b"%d" % index for index in range(1000)])

    def test_a_reader_far_behind_holds_up_whoever_fills_it_but_not_what_is_urgent(self):
        go = threading.Event()
        outbox = PROGRAM["Outbox"](lambda _: go.wait(10), bytes)
        for _ in range(65):
            outbox.put(b"x" * 1024 * 1024) if outbox.size < 64 * 1024 * 1024 else None
        filler = threading.Thread(target=outbox.put, args=(b"late",), daemon=True)
        filler.start()
        filler.join(0.2)
        self.assertTrue(filler.is_alive())
        urgent = threading.Thread(target=outbox.put, args=(b"pong", True), daemon=True)
        urgent.start()
        urgent.join(5)
        self.assertFalse(urgent.is_alive())
        self.assertTrue(filler.is_alive())
        go.set()
        filler.join(10)
        self.assertFalse(filler.is_alive())
        self.assertTrue(outbox.drain(10))

    def test_once_the_other_side_is_gone_nobody_waits(self):
        gone = threading.Event()

        def write(_):
            raise BrokenPipeError

        outbox = PROGRAM["Outbox"](write, bytes, gone.set)
        outbox.put(b"x")
        self.assertTrue(gone.wait(10))
        outbox.put(b"y")
        self.assertFalse(outbox.drain(10))


class ImagesTest(ScratchTest):
    def setUp(self):
        super().setUp()
        self.home = os.path.join(self.folder, "codex-images")

    def images(self, name="one"):
        return PROGRAM["Images"](os.path.join(self.home, name))

    def store(self, images, key="a", data=PNG, media="image/png", offset=0, is_last=True):
        text = base64.b64encode(data).decode()
        return images.store({"id": key, "media": media, "data": text, "offset": offset, "isLast": is_last})

    def reason(self, answer):
        self.assertEqual((answer["type"], answer["id"]), ("image_failed", "a"))
        return answer["reason"]

    def test_every_kind_starts_as_it_should(self):
        images = self.images()
        kinds = {
            "image/png": ("a.png", PNG),
            "image/jpeg": ("a.jpg", b"\xff\xd8\xff\xe0 rest"),
            "image/gif": ("a.gif", b"GIF89a rest"),
            "image/webp": ("a.webp", b"RIFF\x0a\x00\x00\x00WEBP rest"),
        }
        for media, (name, data) in kinds.items():
            path = os.path.join(self.home, "one", name)
            stored = {"type": "image_stored", "id": "a", "path": path}
            self.assertEqual(self.store(images, data=data, media=media), stored)
            self.assertEqual(self.reason(self.store(images, data=b"rest", media=media)), "content")
        self.assertEqual(self.reason(self.store(images, media="image/svg+xml")), "media")

    def test_a_key_that_is_no_plain_name_makes_no_file(self):
        images = self.images()
        for key in ("../a", "", "a/b", "a.b", None, "x" * 65):
            self.assertIsNone(self.store(images, key=key))
        self.assertFalse(os.path.exists(self.home))

    def test_pieces_have_to_follow_each_other(self):
        images = self.images()
        self.assertIsNone(self.store(images, data=PNG[:10], is_last=False))
        self.assertEqual(self.reason(self.store(images, data=PNG[20:], offset=20)), "offset")
        # The rest of one that failed is passed over: one image, one answer.
        self.assertIsNone(self.store(images, data=PNG[20:], offset=20))
        self.assertEqual(self.store(images)["type"], "image_stored")

    def test_one_that_is_too_large_or_no_base64_fails(self):
        images = self.images()
        self.assertIsNone(self.store(images, data=PNG + bytes(8 * 1024 * 1024 - 300), is_last=False))
        size = len(PNG) + 8 * 1024 * 1024 - 300
        self.assertEqual(self.reason(self.store(images, data=bytes(300), offset=size)), "size")
        self.assertEqual(self.reason(images.store({"id": "a", "media": "image/png", "data": "%%"})), "data")
        self.assertEqual(self.reason(images.store({"id": "a", "media": "image/png"})), "data")

    def test_it_stores_nothing_outside_a_folder_meant_for_images(self):
        images = PROGRAM["Images"](os.path.join(self.folder, "work"))
        self.assertEqual(self.reason(self.store(images)), "folder")
        self.assertEqual(os.listdir(self.folder), [])

    def test_a_link_in_the_way_is_replaced_and_never_followed(self):
        images = self.images()
        self.store(images, key="b")
        victim = os.path.join(self.folder, "victim")
        with open(victim, "w") as file:
            file.write("mine")
        os.symlink(victim, os.path.join(self.home, "one", "a.png"))
        self.assertEqual(self.store(images)["type"], "image_stored")
        with open(victim) as file:
            self.assertEqual(file.read(), "mine")

    def test_only_its_own_files_are_removed(self):
        images = self.images()
        self.store(images)
        images.remove()
        self.assertEqual(os.listdir(self.home), [])
        images = self.images()
        self.store(images)
        kept = os.path.join(self.home, "one", "notes.txt")
        with open(kept, "w"):
            pass
        images.remove()
        self.assertEqual(os.listdir(os.path.dirname(kept)), ["notes.txt"])

    def test_the_folders_of_killed_relays_are_swept_and_those_in_use_are_not(self):
        live, new = self.images("live"), self.images("new")
        self.store(live)
        dead = os.path.join(self.home, "dead")
        os.mkdir(dead)
        with open(os.path.join(dead, "a.png"), "wb") as file:
            file.write(PNG)
        elsewhere = os.path.join(self.folder, "elsewhere")
        os.mkdir(elsewhere)
        with open(os.path.join(elsewhere, "a.png"), "wb") as file:
            file.write(PNG)
        os.symlink(elsewhere, os.path.join(self.home, "link"))
        new.sweep()
        self.assertEqual(sorted(os.listdir(self.home)), ["link", "live"])
        self.assertEqual(os.listdir(os.path.join(self.home, "live")), ["a.png"])
        self.assertEqual(os.listdir(elsewhere), ["a.png"])

    def test_nothing_is_swept_where_a_link_leads(self):
        pictures = os.path.join(self.folder, "pictures", "2026")
        os.makedirs(pictures)
        with open(os.path.join(pictures, "a.png"), "wb") as file:
            file.write(PNG)
        os.symlink(os.path.join(self.folder, "pictures"), self.home)
        self.images().sweep()
        self.assertEqual(os.listdir(pictures), ["a.png"])

    def test_a_folder_that_was_cleared_away_is_made_again(self):
        images = self.images()
        self.assertEqual(self.store(images)["type"], "image_stored")
        shutil.rmtree(self.home)
        stored = self.store(images, key="b")
        self.assertEqual(stored["path"], os.path.join(self.home, "one", "b.png"))
        self.assertTrue(os.path.exists(stored["path"]))
        images.remove()
        self.assertFalse(os.path.exists(os.path.join(self.home, "one")))

    def test_a_folder_a_sweep_holds_for_a_moment_is_waited_for(self):
        os.makedirs(os.path.join(self.home, "one"))
        held = os.open(os.path.join(self.home, "one"), os.O_RDONLY)
        fcntl.flock(held, fcntl.LOCK_EX)

        def let_go():
            time.sleep(0.05)
            os.rmdir(os.path.join(self.home, "one"))
            os.close(held)

        threading.Thread(target=let_go).start()
        self.assertEqual(self.store(self.images())["type"], "image_stored")

    def test_one_beside_it_does_while_the_relay_before_still_ends(self):
        before, after, last = self.images(), self.images(), self.images()
        self.store(before, key="old")
        for images, folder in ((after, "one-1"), (last, "one-2")):
            stored = {"type": "image_stored", "id": "a", "path": os.path.join(self.home, folder, "a.png")}
            self.assertEqual(self.store(images), stored)
            self.assertEqual(self.store(images), stored, "it stays where it is")
        before.remove()
        self.assertEqual(sorted(os.listdir(self.home)), ["one-1", "one-2"])
        # Another relay clears away nothing of theirs, and each its own.
        self.images("new").sweep()
        after.remove()
        self.assertEqual(os.listdir(self.home), ["one-2"])
        last.remove()
        self.assertEqual(os.listdir(self.home), [])

    def test_with_every_folder_held_it_says_that_it_has_none(self):
        held = [self.images() for _ in range(1 + PROGRAM["FOLDERS_BESIDE"])]
        for images in held:
            self.assertEqual(self.store(images)["type"], "image_stored")
        self.assertEqual(self.reason(self.store(self.images())), "folder")
        held[0].remove()
        self.assertEqual(self.store(self.images())["path"], os.path.join(self.home, "one", "a.png"))

    def test_a_folder_a_sweep_removed_just_before_it_was_locked_is_made_again(self):
        path, lock, removed = os.path.join(self.home, "one"), fcntl.flock, []

        def late_lock(folder, how):
            if not removed:
                removed.append(os.rmdir(path))
            return lock(folder, how)

        with mock.patch.object(fcntl, "flock", late_lock):
            self.assertEqual(self.store(self.images())["type"], "image_stored")
        self.assertEqual(os.listdir(path), ["a.png"])


class LeftoversTest(ScratchTest):
    """With a made-up /proc: what a sandbox really mounts is tried against the official program."""

    NAMES = (".agents", ".aws", ".codex", ".git")

    def setUp(self):
        super().setUp()
        self.project = os.path.join(self.folder, "a project")
        self.proc = os.path.join(self.folder, "proc")
        self.record = os.path.join(self.folder, "record")
        os.mkdir(self.project)
        os.mkdir(self.proc)
        self.pauses = PROGRAM["TIDY_PAUSES_S"]
        PROGRAM["TIDY_PAUSES_S"] = (0, 0.01, 0.01, 0.01)
        self.addCleanup(PROGRAM.__setitem__, "TIDY_PAUSES_S", self.pauses)

    def path(self, name):
        return os.path.join(self.project, name)

    def make(self, *names):
        for name in names:
            os.mkdir(self.path(name))

    def here(self):
        return tuple(sorted(name for name in os.listdir(self.project) if name.startswith(".")))

    def leftovers(self):
        return PROGRAM["Leftovers"](self.project, self.proc, self.record)

    def turn(self, leftovers, kind, thread="t"):
        leftovers.hear({"method": f"turn/{kind}", "params": {"threadId": thread}})

    def tidy(self, leftovers):
        leftovers.tidy()
        leftovers.finish(10)

    def sandbox(self, pid, *names):
        """A process whose own mounts stand on `names`."""
        folder = os.path.join(self.proc, str(pid))
        os.makedirs(os.path.join(folder, "ns"))
        os.symlink(f"mnt:[{pid}]", os.path.join(folder, "ns", "mnt"))
        with open(os.path.join(folder, "mountinfo"), "w") as file:
            file.write("1 0 0:1 / / rw - ext4 /dev/vda rw\n")
            for name in names:
                place = self.path(name).replace(" ", "\\040")
                file.write(f"2 1 0:2 / {place} ro,nosuid - tmpfs tmpfs ro\n")

    def entry(self, name):
        """Where the official record speaks of a folder that is there."""
        above, found = os.lstat(self.project), os.lstat(self.path(name))
        return os.path.join(self.record, f"object-{above.st_dev}-{above.st_ino}-{found.st_dev}-{found.st_ino}")

    def note(self, *names, says=b"synthetic\n", age=0):
        """The official record's word on folders that are there, `age` seconds before they were made."""
        for name in names:
            entry, found = self.entry(name), os.lstat(self.path(name))
            os.makedirs(entry)
            for file_name, text in (("129", says), ("name", name.encode())):
                with open(os.path.join(entry, file_name), "wb") as file:
                    file.write(text)
                os.utime(os.path.join(entry, file_name), (found.st_mtime - age,) * 2)

    def test_what_a_sandbox_made_before_this_relay_came_goes(self):
        self.make(*self.NAMES)
        self.note(*self.NAMES)
        self.tidy(self.leftovers())
        self.assertEqual(self.here(), ())

    def test_what_another_conversations_sandbox_made_goes_once_it_is_done(self):
        leftovers = self.leftovers()
        self.make(*self.NAMES)
        self.note(*self.NAMES)
        self.sandbox(41, *self.NAMES)
        leftovers.look()
        self.turn(leftovers, "started")
        self.turn(leftovers, "completed")
        self.tidy(leftovers)
        self.assertEqual(self.here(), self.NAMES)
        shutil.rmtree(os.path.join(self.proc, "41"))
        self.tidy(leftovers)
        self.assertEqual(self.here(), ())

    def test_what_the_record_does_not_name_is_the_persons(self):
        self.make(*self.NAMES)
        self.note(".agents", ".aws")
        self.note(".git", says=b"existing\n")
        self.tidy(self.leftovers())
        self.assertEqual(self.here(), (".codex", ".git"))

    def test_a_folder_newer_than_what_the_record_says_is_the_persons(self):
        """A disk gives the number of a removed folder to the next one."""
        self.make(*self.NAMES)
        self.note(*self.NAMES, age=60)
        self.tidy(self.leftovers())
        self.assertEqual(self.here(), self.NAMES)

    def test_a_pipe_in_the_record_keeps_nobody_waiting(self):
        """A command in a sandbox may write there too."""
        self.make(*self.NAMES)
        self.note(".agents", ".aws", ".codex")
        os.makedirs(self.entry(".git"))
        os.mkfifo(os.path.join(self.entry(".git"), "129"))
        looking = threading.Thread(target=lambda: self.tidy(self.leftovers()), daemon=True)
        looking.start()
        looking.join(10)
        self.assertEqual(self.here(), (".git",))

    def test_what_a_killed_sandbox_left_goes(self):
        leftovers = self.leftovers()
        self.turn(leftovers, "started")
        self.make(*self.NAMES)
        self.turn(leftovers, "completed")
        self.tidy(leftovers)
        self.assertEqual(self.here(), ())

    def test_what_was_there_before_the_turn_stays(self):
        self.make(".codex", ".git")
        leftovers = self.leftovers()
        self.turn(leftovers, "started")
        self.make(".agents", ".aws")
        self.turn(leftovers, "completed")
        self.tidy(leftovers)
        self.assertEqual(self.here(), (".codex", ".git"))

    def test_what_came_after_the_turn_stays(self):
        leftovers = self.leftovers()
        self.turn(leftovers, "started")
        self.turn(leftovers, "completed")
        self.make(*self.NAMES)
        self.tidy(leftovers)
        self.assertEqual(self.here(), self.NAMES)

    def test_some_without_the_others_are_nobody_elses(self):
        """A sandbox makes all that are missing: one alone the person made, or the model."""
        leftovers = self.leftovers()
        self.turn(leftovers, "started")
        self.make(".codex")
        self.turn(leftovers, "completed")
        self.tidy(leftovers)
        self.assertEqual(self.here(), (".codex",))

    def test_nothing_with_something_in_it_is_touched(self):
        leftovers = self.leftovers()
        self.turn(leftovers, "started")
        self.make(*self.NAMES)
        self.turn(leftovers, "completed")
        with open(self.path(".codex/config.toml"), "w"):
            pass
        self.tidy(leftovers)
        self.assertEqual(self.here(), (".codex",))
        self.assertEqual(os.listdir(self.path(".codex")), ["config.toml"])

    def test_a_sandbox_still_at_work_keeps_them_until_the_next_time(self):
        leftovers = self.leftovers()
        self.turn(leftovers, "started")
        self.make(*self.NAMES)
        self.turn(leftovers, "completed")
        self.sandbox(41, *self.NAMES)
        self.tidy(leftovers)
        self.assertEqual(self.here(), self.NAMES)
        # Another turn began meanwhile: they are still not the person's.
        leftovers.look()
        shutil.rmtree(os.path.join(self.proc, "41"))
        self.tidy(leftovers)
        self.assertEqual(self.here(), ())

    def test_a_sandbox_that_goes_a_moment_later_is_waited_for(self):
        PROGRAM["TIDY_PAUSES_S"] = (0,) + (0.02,) * 20
        leftovers = self.leftovers()
        self.turn(leftovers, "started")
        self.make(*self.NAMES)
        self.sandbox(41, ".aws")
        self.turn(leftovers, "completed")
        leftovers.tidy()
        time.sleep(0.1)
        self.assertEqual(self.here(), (".aws",))
        shutil.rmtree(os.path.join(self.proc, "41"))
        leftovers.finish(10)
        self.assertEqual(self.here(), ())

    def test_one_a_sandbox_mounted_on_since_the_last_look_stays(self):
        leftovers = self.leftovers()
        self.turn(leftovers, "started")
        self.make(*self.NAMES)
        self.turn(leftovers, "completed")
        free = leftovers.remove({})
        self.sandbox(41, ".aws")
        leftovers.remove(free)
        self.assertEqual(self.here(), (".aws",))

    def test_the_mounts_of_every_sandbox_count(self):
        paths = [self.path(name) for name in self.NAMES]
        for pid, name in enumerate(self.NAMES, 41):
            self.sandbox(pid, name)
        self.assertEqual(PROGRAM["mounted"](paths, self.proc), set(paths))

    def test_one_made_anew_by_another_sandbox_is_looked_at_anew(self):
        """Free in one look and another folder in the next: a sandbox may be about to mount on it."""
        leftovers = self.leftovers()
        self.turn(leftovers, "started")
        self.make(*self.NAMES)
        self.turn(leftovers, "completed")
        free = leftovers.remove({})
        os.rename(self.path(".aws"), os.path.join(self.folder, "was"))
        self.make(".aws")
        self.assertIsNone(leftovers.remove(free))
        self.assertEqual(self.here(), (".aws",))

    def test_an_agents_turn_inside_the_conversations_changes_nothing(self):
        leftovers = self.leftovers()
        self.turn(leftovers, "started")
        self.make(*self.NAMES)
        leftovers.looked_at -= 60
        self.turn(leftovers, "started", "agent")
        self.turn(leftovers, "completed", "agent")
        self.turn(leftovers, "completed")
        self.tidy(leftovers)
        self.assertEqual(self.here(), ())

    def test_a_turn_somebody_else_began_is_looked_at_as_it_starts(self):
        leftovers = self.leftovers()
        self.make(".codex")
        leftovers.looked_at -= 60
        self.turn(leftovers, "started")
        self.make(".agents", ".aws", ".git")
        self.turn(leftovers, "completed")
        self.tidy(leftovers)
        self.assertEqual(self.here(), (".codex",))

    def test_a_late_start_does_not_take_the_sandboxs_for_the_persons(self):
        leftovers = self.leftovers()
        leftovers.look()
        self.make(*self.NAMES)
        self.turn(leftovers, "started")
        self.turn(leftovers, "completed")
        self.tidy(leftovers)
        self.assertEqual(self.here(), ())

    def test_the_folder_it_moved_to_is_the_one_looked_at(self):
        leftovers = self.leftovers()
        self.project = os.path.join(self.folder, "moved")
        os.mkdir(self.project)
        self.make(".codex")
        leftovers.enter(self.project)
        self.turn(leftovers, "started")
        self.make(".agents", ".aws", ".git")
        self.turn(leftovers, "completed")
        self.tidy(leftovers)
        self.assertEqual(self.here(), (".codex",))


if __name__ == "__main__":
    unittest.main()
