"""Checks that old pictures are found in the app-server's record, whose lines here are made up after
real ones. Run: python3 -I test_pictures.py"""

import base64
import json
import os
import shutil
import tempfile
import threading
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
with open(os.path.join(HERE, "assemble.py"), encoding="utf-8") as source:
    exec(compile(source.read(), "assemble.py", "exec"))  # noqa: S102

PROGRAM = {"__name__": "combined"}
exec(compile(SOURCE, "combined", "exec"), PROGRAM)  # noqa: S102

MAIN = "01a2a590-3581-7662-a77e-a94ff6f7a12d"
FORK = "01a2a590-36ab-7f41-aa36-bc66b3d44ebe"
FIRST = "01a2a590-35bb-7961-95bc-5492b5156ca3"
SECOND = "01a2a590-3600-7532-8268-814a1122c068"
TURN = "01a2a590-35b7-7a02-8c1e-5b0f1c3f7a90"
NEXT = "01a2a590-36c1-7c33-9d2f-0a4be2d15c11"
STORED = "/home/me/.cache/cm/codex-images/host-1/{}.png"
UNREADABLE = "image content omitted because it could not be processed"


def png(words):
    return b"\x89PNG\r\n\x1a\n" + words.encode()


def data_url(data, media="image/png"):
    return f"data:{media};base64,{base64.b64encode(data).decode()}"


def line(kind, payload):
    return {"timestamp": "2026-12-24T01:00:21.287Z", "ordinal": 0, "type": kind, "payload": payload}


def meta(conversation, origin=None):
    base = {"history_base": {"thread_id": origin, "end_ordinal_exclusive": 35}} if origin else {}
    return line("session_meta", {"id": conversation, "history_mode": "paginated", **base})


def words(text):
    return {"type": "input_text", "text": text}


def shown(path, data, number=1):
    """What the model gets of a picture that is a file: no `data` when it could not be read."""
    picture = {"type": "input_image", "image_url": data_url(data), "detail": "original"} if data else words(UNREADABLE)
    return [words(f'<image name=[Image #{number}] path="{path}">'), picture, words("</image>")]


def message(key, parts, said, turn="t"):
    """The two lines of a person's message: as the model got it, and as the app-server tells of it."""
    item = {"type": "UserMessage", "id": key, "content": parts}
    return [
        line("response_item", {"type": "message", "id": f"msg_{key}", "role": "user", "content": said}),
        line("event_msg", {"type": "item_completed", "turn_id": turn, "item": item}),
    ]


def stored(name, data, key=FIRST, turn="t"):
    """A message with one picture of the app's own, and words."""
    path = STORED.format(name)
    parts = [{"type": "local_image", "path": path}, {"type": "text", "text": "look", "text_elements": []}]
    return message(key, parts, [*shown(path, data), words("look")], turn)


def reply(text):
    item = {"type": "AgentMessage", "id": "m1", "content": [{"type": "Text", "text": text}]}
    return line("event_msg", {"type": "item_completed", "turn_id": "t", "item": item})


class RecordTest(unittest.TestCase):
    def setUp(self):
        self.home = os.path.realpath(tempfile.mkdtemp(dir="/tmp"))
        self.addCleanup(shutil.rmtree, self.home)

    def write(self, conversation, lines, folder="sessions/2026/12/24", tail=b""):
        path = os.path.join(self.home, folder, f"rollout-2026-12-24T10-00-21-{conversation}.jsonl")
        os.makedirs(os.path.dirname(path), exist_ok=True)
        with open(path, "wb") as file:
            for each in lines:
                file.write(json.dumps(each, ensure_ascii=False, separators=(",", ":")).encode() + b"\n")
            file.write(tail)


class ReadingTest(RecordTest):
    def read(self, reference, index=0, conversation=MAIN):
        """The picture's kind and its bytes; None when there is none to show."""
        try:
            media, data = PROGRAM["read_picture"](self.home, conversation, reference, index)
        except (PROGRAM["NoPicture"], LookupError):
            return None
        return media, base64.b64decode(data, validate=True)

    def test_one_is_found_by_its_message_and_by_its_own_name(self):
        one, two = stored("img-1", png("one")), stored("img-2", png("two"), SECOND)
        self.write(MAIN, [meta(MAIN), *one, reply("I see it"), *two, reply("and that")])
        for reference in (FIRST, "img-1"):
            self.assertEqual(self.read(reference), ("image/png", png("one")))
        for reference in (SECOND, "img-2"):
            self.assertEqual(self.read(reference), ("image/png", png("two")))
        for reference, index in ((FIRST, 1), ("img-3", 0), ("img", 0), ("look", 0), (MAIN, 0)):
            self.assertIsNone(self.read(reference, index), (reference, index))

    def test_several_of_one_message_keep_their_places(self):
        paths = [STORED.format(name) for name in ("img-1", "img-2")]
        parts = [
            {"type": "local_image", "path": paths[0]},
            {"type": "text", "text": "between", "text_elements": []},
            {"type": "local_image", "path": paths[1]},
        ]
        said = [*shown(paths[0], png("one")), words("between"), *shown(paths[1], png("two"), 2)]
        self.write(MAIN, [meta(MAIN), *message(FIRST, parts, said)])
        self.assertEqual([self.read(FIRST, index)[1] for index in (0, 1)], [png("one"), png("two")])
        self.assertEqual(self.read("img-2"), ("image/png", png("two")))

    def test_those_a_turn_opened_with_are_found_by_the_turn(self):
        paths = [STORED.format(name) for name in ("img-1", "img-2")]
        parts = [{"type": "local_image", "path": path} for path in paths]
        said = [*shown(paths[0], png("one")), *shown(paths[1], png("two"), 2)]
        # The third was said into the turn while it ran.
        turn = [*message(FIRST, parts, said, TURN), reply("both"), *stored("img-3", png("three"), SECOND, TURN)]
        self.write(MAIN, [meta(MAIN), *turn, *stored("img-4", png("four"), "m-4", NEXT)])
        self.write(FORK, [meta(FORK, MAIN)])
        for conversation in (MAIN, FORK):
            found = [self.read(TURN, index, conversation) for index in range(3)]
            self.assertEqual(found, [("image/png", png("one")), ("image/png", png("two")), None])
            self.assertEqual(self.read(NEXT, conversation=conversation), ("image/png", png("four")))
        self.assertEqual(self.read(SECOND), ("image/png", png("three")))

    def test_a_turn_that_opened_without_one_is_not_given_a_later_one(self):
        said = [{"type": "text", "text": "go on", "text_elements": []}]
        opening = message(FIRST, said, [words("go on")], TURN)
        self.write(MAIN, [meta(MAIN), *opening, *stored("img-1", png("one"), SECOND, TURN)])
        self.assertIsNone(self.read(TURN))
        self.assertEqual(self.read("img-1"), ("image/png", png("one")))

    def test_one_the_model_was_not_shown_is_never_taken_for_another(self):
        paths = [STORED.format(name) for name in ("img-1", "img-2", "img-3")]
        parts = [{"type": "local_image", "path": path} for path in paths]
        gone = words(f"Codex could not read the local image at `{paths[1]}`: No such file or directory (os error 2)")
        for unread in (shown(paths[1], None, 2), [gone]):
            said = [*shown(paths[0], png("one")), *unread, *shown(paths[2], png("three"), 3)]
            self.write(MAIN, [meta(MAIN), *message(FIRST, parts, said)])
            found = [self.read(FIRST, index) for index in range(3)]
            self.assertEqual(found, [("image/png", png("one")), None, ("image/png", png("three"))])

    def test_one_attached_in_a_terminal_is_found_whatever_its_name(self):
        path = '/home/me/a "photo" & <b> \n照片.png'
        parts = [{"type": "local_image", "path": path}]
        self.write(MAIN, [meta(MAIN), *message(FIRST, parts, shown(path, png("one")))])
        self.assertEqual(self.read(FIRST), ("image/png", png("one")))

    def test_one_of_another_client_that_came_as_data_is_found(self):
        parts = [{"type": "image", "image_url": data_url(b"\xff\xd8\xff one", "image/jpeg")}]
        self.write(MAIN, [meta(MAIN), *message(FIRST, parts, [words(UNREADABLE)])])
        self.assertEqual(self.read(FIRST), ("image/jpeg", b"\xff\xd8\xff one"))

    def test_a_copy_of_a_conversation_leads_to_what_was_said_before_it(self):
        self.write(MAIN, [meta(MAIN), *stored("img-1", png("one"))])
        self.write(FORK, [meta(FORK, MAIN), *stored("img-2", png("two"), SECOND)])
        self.assertEqual(self.read("img-1", conversation=FORK), ("image/png", png("one")))
        self.assertEqual(self.read("img-2", conversation=FORK), ("image/png", png("two")))
        self.assertIsNone(self.read("img-2"))

    def test_copies_that_name_each_other_come_to_an_end(self):
        self.write(MAIN, [meta(MAIN, FORK)])
        self.write(FORK, [meta(FORK, MAIN)])
        self.assertIsNone(self.read("img-1"))

    def test_one_set_aside_is_read_too(self):
        self.write(MAIN, [meta(MAIN), *stored("img-1", png("one"))], folder="archived_sessions")
        self.assertEqual(self.read("img-1"), ("image/png", png("one")))
        self.assertIsNone(self.read("img-1", conversation=FORK))

    def test_what_is_said_of_a_picture_is_no_picture(self):
        told = json.dumps(stored("img-1", png("fake")))
        both = [meta(MAIN), reply(f"/img-1. {told}"), *stored("img-1", png("one")), reply("/img-1.png")]
        self.write(MAIN, both)
        self.assertEqual(self.read("img-1"), ("image/png", png("one")))

    def test_a_line_that_is_none_or_not_yet_whole_is_passed_over(self):
        lines = [meta(MAIN), *stored("img-1", png("one"))]
        self.write(MAIN, lines, tail=b'not json /img-1.\n[1]\n{"payload":{"item":{"id":"img-9')
        self.assertEqual(self.read("img-1"), ("image/png", png("one")))
        self.assertIsNone(self.read("img-9"))

    def test_a_line_too_long_to_hold_costs_only_itself(self):
        path = STORED.format("img-1")
        same = [{"type": "local_image", "path": path}]
        short, long = shown(path, png("one")), shown(path, b"\x89PNG" + bytes(9000))
        both = [*message(FIRST, same, short), *message(SECOND, same, long)]
        self.write(MAIN, [meta(MAIN), *both, *stored("img-2", png("two"))])
        self.addCleanup(PROGRAM.update, MAX_RECORD_LINE=PROGRAM["MAX_RECORD_LINE"])
        PROGRAM["MAX_RECORD_LINE"] = 4000
        # Nor does the picture of the message before it stand in for its own.
        self.assertIsNone(self.read(SECOND))
        self.assertEqual(self.read("img-2"), ("image/png", png("two")))

    def test_nothing_but_a_picture_ever_comes_out(self):
        path = STORED.format("img-1")
        for url in ("data:text/html;base64,PGI+", "https://example.com/a.png", "data:image/png;base64,%%", "secret"):
            said = [words(f'<image name=[Image #1] path="{path}">'), {"type": "input_image", "image_url": url}]
            self.write(MAIN, [meta(MAIN), *message(FIRST, [{"type": "local_image", "path": path}], said)])
            self.assertIsNone(self.read("img-1"), url)
        for conversation, reference, index in (
            ("../" + MAIN, "img-1", 0),
            ("*", "img-1", 0),
            (MAIN, "img-1/../x", 0),
            (MAIN, "", 0),
            (MAIN, FIRST, -1),
            (MAIN, FIRST, 100),
            (MAIN, FIRST, True),
        ):
            self.assertIsNone(self.read(reference, index, conversation))


class AnsweringTest(RecordTest):
    def setUp(self):
        super().setUp()
        self.addCleanup(PROGRAM.update, RECORDS_HOME=PROGRAM["RECORDS_HOME"])
        PROGRAM["RECORDS_HOME"] = self.home

    def answer(self, **command):
        """All it says to one command, the last of it the end."""
        told, over = [], threading.Event()

        def emit(message):
            told.append(message)
            if message["type"] != "history_image_chunk":
                over.set()

        PROGRAM["start_picture"](emit, {"requestId": "q-1", **command})
        self.assertTrue(over.wait(20))
        return told

    def test_a_large_one_comes_in_lines_the_app_keeps(self):
        large = png("") + os.urandom(1024 * 1024)
        self.write(MAIN, [meta(MAIN), *stored("img-1", large)])
        told = self.answer(id=MAIN, ref="img-1", index=0)
        *pieces, end = told
        self.assertEqual(end, {"type": "history_image_end", "requestId": "q-1", "chunks": 3, "mediaType": "image/png"})
        self.assertEqual({(each["type"], each["requestId"]) for each in pieces}, {("history_image_chunk", "q-1")})
        self.assertLess(max(len(json.dumps(each)) for each in pieces), PROGRAM["MAX_LINE"])
        self.assertEqual(b"".join(base64.b64decode(each["data"], validate=True) for each in pieces), large)

    def test_whatever_it_is_asked_it_answers_and_says_nothing_of_what_it_read(self):
        failed = [{"type": "history_failed", "requestId": "q-1"}]
        self.write(MAIN, [meta(MAIN), *stored("img-1", png("one"))])
        self.write(FORK, [line("session_meta", "words"), line("event_msg", None), {}, []])
        for command in (
            {"id": MAIN, "ref": "img-2", "index": 0},
            {"id": MAIN, "ref": FIRST, "index": 7},
            {"id": FORK, "ref": "img-1", "index": 0},
            {"id": MAIN},
            {"id": None, "ref": 3, "index": "0"},
        ):
            with self.subTest(command=command):
                self.assertEqual(self.answer(**command), failed)

    def test_only_so_many_are_read_at_once_and_each_gives_its_place_back(self):
        self.write(MAIN, [meta(MAIN), *stored("img-1", png("one"))])
        asked = {"id": MAIN, "ref": "img-1", "index": 0}
        for _ in range(3 * PROGRAM["MAX_PICTURES_READ"]):
            self.assertEqual(self.answer(**asked)[-1]["type"], "history_image_end")
        slots = PROGRAM["picture_slots"]
        for _ in range(PROGRAM["MAX_PICTURES_READ"]):
            # The one before may still be on its way out.
            self.assertTrue(slots.acquire(timeout=5))
            self.addCleanup(slots.release)
        self.assertEqual(self.answer(**asked), [{"type": "history_failed", "requestId": "q-1"}])

    def test_one_that_names_no_request_is_not_answered(self):
        told = []
        for request in (None, 3, "", "Q 1", "q" * 41):
            PROGRAM["start_picture"](told.append, {"requestId": request, "id": MAIN, "ref": "img-1", "index": 0})
        self.assertEqual(told, [])


if __name__ == "__main__":
    unittest.main()
