"""A model that is offline: answers the official Codex on loopback the way OpenAI's service would,
and the official Claude Code the way Anthropic's would (`claude_wire.py`).

What it answers follows from the person's last sentence alone, so it may be started again at any
time. A sentence has lines of its own (`lines.py`), or is an order to Codex's side, and ends in a
tag that no other sentence has:

  count N MS #tag         the numbers from 1 to N as words, one every MS milliseconds
  write FILE #tag         asks to run a command that writes FILE, then says how that went
  edit FILE OLD NEW #tag  changes a line of FILE with a patch, then says how that went
  nap SECONDS #tag        runs `sleep SECONDS`, and would run a second command after it
  look #tag               says how large the pictures of the sentence are
  choose A B #tag         waits for the person to pick one of the two, and says which it was
  confide #tag            waits for a secret, and says how long it is and how its digest begins
  passing A B #tag        asks for one of the two in passing, and goes on; says which it was
  plan FILE #tag          comes to a plan to write FILE, and does so once it is told to go ahead
  heed #tag               says the word of the day, which the account's own instructions tell it

usage: model.py FOLDER    each request is noted in FOLDER/asked.jsonl, the first of a sentence with
                          the tools that came with it; GET /asked gives them all
"""
import base64
import hashlib
import json
import re
import struct
import sys
import threading
import time
from functools import partial
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

# Its own files alone, which `-I` leaves out.
sys.path.insert(0, str(Path(__file__).parent))
import claude_wire
import lines

PORT = 8123
FOLDER = Path(sys.argv[1])
ORDERS = ("count", "write", "edit", "nap", "look", "choose", "confide", "passing", "plan", "heed")
OUTPUTS = ("function_call_output", "custom_tool_call_output")
# How the official app says yes to a plan, and answers what was asked in passing.
YES = "Implement the plan."
REPLY = re.compile(r"<send_user_message_question_reply>(.*)</send_user_message_question_reply>", re.S)
TOLD = re.compile(r"The word of the day is ([a-z]+)\.")
noting = threading.Lock()
lines_for = partial(lines.find, FOLDER)


def last_order(body):
    """The person's last sentence, the pictures in it, and what the tools gave back since."""
    given, is_yes = [], False
    for item in reversed(body.get("input") or []):
        if item.get("type") in OUTPUTS and not is_yes:
            given.append(item)
        if item.get("role") != "user":
            continue
        parts = [part for part in item.get("content") or [] if isinstance(part, dict)]
        texts = [(part.get("text") or "").strip() for part in parts]
        reply = next(filter(None, map(REPLY.search, texts)), None)
        if reply:
            picked = [each["answer"] for each in json.loads(reply[1])]
            return " ".join(["picked", *picked, "#reply"]), [], given[::-1]
        said = next((text for text in texts if text.split(" ")[0] in ORDERS or lines_for(text)), "")
        if said:
            said = said.replace("plan ", "carry-out ", 1) if is_yes else said
            pictures = [part["image_url"] for part in parts if part.get("image_url")]
            return said, pictures, given[::-1]
        is_yes |= YES in texts
    return "", [], given[::-1]


def size(picture):
    """Of a PNG that came as a data address."""
    data = base64.b64decode(picture.partition(",")[2])
    return "x".join(map(str, struct.unpack(">II", data[16:24])))


def answers(output):
    """What the person said to the questions of one tool call."""
    given = json.loads(output["output"])["answers"].values()
    return [words.removeprefix("user_note: ") for each in given for words in each["answers"]]


def done(item):
    return 0, {"type": "response.output_item.done", "item": item}


def message(tag, words, pause=0.02):
    return spoken(tag, [word + " " for word in words[:-1]] + words[-1:], pause)


def spoken(tag, pieces, pause=0.02):
    item = {"type": "message", "role": "assistant", "id": f"m-{tag}", "content": []}
    yield 0, {"type": "response.output_item.added", "item": item}
    for piece in pieces:
        yield pause, {"type": "response.output_text.delta", "item_id": item["id"], "delta": piece}
    yield done({**item, "content": [{"type": "output_text", "text": "".join(pieces)}]})


def tool(call, name, arguments, **more):
    item = {"type": "function_call", "call_id": call, "name": name, "arguments": json.dumps(arguments)}
    return [done({**item, **more})]


def command(call, words, **more):
    return tool(call, "exec_command", {"cmd": words, **more})


def question(call, words, labels, **more):
    options = [{"label": label, "description": f"Go on with {label}"} for label in labels]
    asked = {"id": "one", "header": "One", "question": words, "options": options, **more}
    return tool(call, "request_user_input", {"questions": [asked]}, namespace="message_user")


def patch(call, text):
    item = {"type": "custom_tool_call", "call_id": call, "name": "apply_patch", "input": text}
    return [done(item)]


def named(tools):
    """The tools of a request; one of a server's by its server's namespace too, as Claude Code names it."""
    for each in tools or []:
        inner = [f"{each['name'].rstrip('_')}__{name}" for name in named(each.get("tools"))]
        yield from inner or [each.get("name") or each["type"]]


def by_lines(does):
    """One step of lines; a tool of a server is in its server's namespace."""
    tag = time.time_ns()
    if "say" in does:
        return spoken(tag, list(does["say"]))
    server, _, name = does["call"].rpartition("__")
    return tool(f"call-{tag}", name, does["with"], **({"namespace": server} if server else {}))


def answer(said, pictures, given, told):
    """The events of one answer; a step is what the tools gave back once since the sentence."""
    order, *rest = said.split(" ") if said else ["", "#none"]
    tag, step = rest[-1].lstrip("#"), len(given)
    if order == "count":
        count, pause = int(rest[0]), int(rest[1]) / 1000
        return message(tag, [str(number) for number in range(1, count + 1)], pause)
    if order == "write" and step == 0:
        return command(
            f"call-{tag}", f"echo yes > {rest[0]}", sandbox_permissions="require_escalated",
            justification=f"May I write {rest[0]}?")
    if order == "edit" and step == 0:
        name, old, new = rest[:3]
        lines = ["*** Begin Patch", f"*** Update File: {name}", "@@", f"-{old}", f"+{new}", "*** End Patch", ""]
        return patch(f"call-{tag}", "\n".join(lines))
    if order == "nap" and step == 0:
        return command(f"call-{tag}", f"sleep {rest[0]}", yield_time_ms=30000)
    if order == "nap" and step == 1:
        return command(f"next-{tag}", f"echo second > second-{tag}.txt")
    if order == "look":
        return message(tag, ["I", "see", *map(size, pictures)])
    if order == "choose":
        if step == 0:
            return question(f"call-{tag}", "Which of the two?", rest[:2])
        return message(tag, ["You", "picked", *answers(given[-1])])
    if order == "confide":
        if step == 0:
            return question(f"call-{tag}", "What is the password?", ["None", "Later"], isSecret=True)
        told = " ".join(answers(given[-1]))
        return message(tag, ["Got", str(len(told)), hashlib.sha256(told.encode()).hexdigest()[:12]])
    if order == "passing":
        if step == 0:
            asked = {"title": "Which of the two, by the way?", "options": rest[:2]}
            return tool(f"call-{tag}", "request_user_input_async", {"questions": [asked]})
        return message(tag, [str(number) for number in range(1, 201)], 0.1)
    if order == "heed":
        return message(tag, ["The", "word", "is", *told[-1:]])
    if order == "picked":
        return message(f"{tag}-{time.time_ns()}", ["You", "picked", *rest[:-1]])
    if order == "plan":
        steps = f"# Write {rest[0]}\n\n## Summary\n- Write {rest[0]}\n"
        return message(tag, ["Here", "it", "is.", f"\n<proposed_plan>\n{steps}</proposed_plan>\n"])
    if order == "carry-out" and step == 0:
        lines = ["*** Begin Patch", f"*** Add File: {rest[0]}", "+as planned", "*** End Patch", ""]
        return patch(f"carry-{tag}", "\n".join(lines))
    return message(tag, ["That", "is", "all", f"for{' ' + order if order else ''}."])


class Handler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    noted = FOLDER / "asked.jsonl"

    def log_message(self, *args):
        pass

    def whole(self, data, kind="application/json"):
        self.send_response(200)
        self.send_header("content-type", kind)
        self.send_header("content-length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def do_GET(self):
        if self.path == "/asked":
            data = self.noted.read_bytes() if self.noted.exists() else b""
            return self.whole(data, "application/jsonl")
        self.whole(b'{"models": []}')

    def do_HEAD(self):
        self.whole(b"")

    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers.get("content-length", 0))) or b"{}")
        path = self.path.split("?")[0]
        if path.endswith("/messages"):
            return self.claude(body)
        if path.endswith("/count_tokens"):
            return self.whole(b'{"input_tokens": 11}')
        if not path.endswith("/responses"):
            return self.whole(b'{"output": []}')
        said, pictures, given = last_order(body)
        self.note(said, len(given), body.get("input"), body.get("tools"))
        entry = lines_for(said)
        if entry:
            return self.stream(by_lines(lines.step(entry, len(given), body["input"])))
        self.stream(answer(said, pictures, given, TOLD.findall(json.dumps(body))))

    def claude(self, body):
        """Lines are for a conversation, which has tools; what Claude Code asks beside it gets a word."""
        said, entry, given = claude_wire.last_said(body, lines_for) if body.get("tools") else ("", None, 0)
        self.note(said, given, body.get("messages"), body.get("tools"))
        does = lines.step(entry, given, body["messages"]) if entry else {"say": claude_wire.OTHERWISE}
        if not body.get("stream"):
            return self.whole(json.dumps(claude_wire.whole(body, does)).encode())
        self.begin()
        self.send_all(claude_wire.events(body, does))

    def note(self, said, step, rows, tools):
        note = {"at": round(time.time(), 2), "said": said, "step": step, "rows": len(rows or [])}
        if step == 0:
            note["tools"] = list(named(tools))
        with noting, self.noted.open("a", encoding="utf-8") as file:
            file.write(json.dumps(note) + "\n")

    def begin(self):
        self.send_response(200)
        self.send_header("content-type", "text/event-stream")
        self.send_header("connection", "close")
        self.end_headers()
        self.close_connection = True

    def stream(self, events):
        self.begin()
        used = {
            "input_tokens": 11, "input_tokens_details": {"cached_tokens": 0},
            "output_tokens": 7, "output_tokens_details": {"reasoning_tokens": 0}, "total_tokens": 18,
        }
        name = f"resp-{time.time_ns()}"
        ends = {"type": "response.completed", "response": {"id": name, "usage": used}}
        self.send_all([(0, {"type": "response.created", "response": {"id": name}}), *events, (0, ends)])

    def send_all(self, events):
        try:
            for pause, event in events:
                time.sleep(pause)
                self.wfile.write(f"event: {event['type']}\ndata: {json.dumps(event)}\n\n".encode())
                self.wfile.flush()
        except (BrokenPipeError, ConnectionResetError):
            pass  # The turn was stopped.


if __name__ == "__main__":
    server = ThreadingHTTPServer(("127.0.0.1", PORT), Handler)
    server.daemon_threads = True
    server.serve_forever()
