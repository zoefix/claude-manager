"""A fake Responses API on loopback. A scene scripts the answers; every request is kept."""
import json
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

from . import events as ev

PORT = 8123


class Reply:
    """One answer: events, and how the stream ends."""

    def __init__(self, events, used=None, end="completed", error=None, headers=None):
        self.events = events
        self.used = used
        self.end = end  # completed, failed, incomplete, cut
        self.error = error or ("server_error", "made up by the test bed")
        self.headers = headers or {}

    def last(self, rid):
        if self.end == "completed":
            return ev.completed(rid, self.used)
        if self.end == "failed":
            return ev.failed(rid, *self.error)
        if self.end == "incomplete":
            return ev.incomplete(rid, self.error[0])
        return None


class Refusal:
    """An HTTP error in place of a stream."""

    def __init__(self, status, body, headers=None):
        self.status = status
        self.body = body
        self.headers = headers or {}


class Model:
    def __init__(self, port=PORT):
        self.port = port
        self.asked = []  # bodies of /responses, in order
        self.other = []  # everything else that was asked for
        self.unscripted = 0
        self.models = {"models": []}
        self._replies = []
        self._lock = threading.Lock()
        server = ThreadingHTTPServer(("127.0.0.1", port), self._handler())
        server.daemon_threads = True
        threading.Thread(target=server.serve_forever, daemon=True).start()

    def reply(self, *parts, when=None, **how):
        """Queue one answer. `when(body)` picks the request it is for; without it the next one."""
        if len(parts) == 1 and isinstance(parts[0], (Reply, Refusal)):
            answer = parts[0]
        else:
            answer = Reply([event for part in parts for event in part], **how)
        with self._lock:
            self._replies.append((when, answer))

    def clear(self):
        with self._lock:
            self._replies.clear()

    def left(self):
        with self._lock:
            return len(self._replies)

    def _take(self, body):
        with self._lock:
            self.asked.append(body)
            rid = f"resp-{len(self.asked)}"
            for at, (when, answer) in enumerate(self._replies):
                if when is None or when(body):
                    del self._replies[at]
                    return rid, answer
            self.unscripted += 1
        return rid, Reply(ev.message("nothing scripted"))

    def _handler(model):
        class Handler(BaseHTTPRequestHandler):
            protocol_version = "HTTP/1.1"

            def log_message(self, *args):
                pass

            def whole(self, status, body, headers=None):
                data = body if isinstance(body, bytes) else json.dumps(body).encode()
                self.send_response(status)
                for name, value in {"content-type": "application/json", **(headers or {})}.items():
                    self.send_header(name, value)
                self.send_header("content-length", str(len(data)))
                self.end_headers()
                self.wfile.write(data)

            def do_GET(self):
                model.other.append(("GET", self.path, None))
                self.whole(200, model.models if "/models" in self.path else {})

            def do_POST(self):
                raw = self.rfile.read(int(self.headers.get("content-length", 0)))
                try:
                    body = json.loads(raw)
                except ValueError:
                    body = {"unreadable": len(raw), "encoding": self.headers.get("content-encoding")}
                if not self.path.endswith("/responses"):
                    model.other.append(("POST", self.path, body))
                    return self.whole(200, {"output": []})
                rid, answer = model._take(body)
                if isinstance(answer, Refusal):
                    return self.whole(answer.status, answer.body, answer.headers)
                self.stream(rid, answer)

            def stream(self, rid, answer):
                self.send_response(200)
                self.send_header("content-type", "text/event-stream")
                self.send_header("connection", "close")
                for name, value in answer.headers.items():
                    self.send_header(name, value)
                self.end_headers()
                last = answer.last(rid)
                try:
                    for pause, event in [(0, ev.created(rid)), *answer.events, *([(0, last)] if last else [])]:
                        if pause:
                            time.sleep(pause)
                        self.wfile.write(f"event: {event['type']}\ndata: {json.dumps(event)}\n\n".encode())
                        self.wfile.flush()
                except (BrokenPipeError, ConnectionResetError):
                    pass
                self.close_connection = True

        return Handler


def thread_of(body):
    """The conversation a request belongs to."""
    return (body.get("client_metadata") or {}).get("thread_id")


def tools(body):
    """Names of the tools a request offers; tools in a namespace as namespace.name."""
    names = []
    for tool in body.get("tools", []):
        inner = tool.get("tools")
        if inner:
            names += [f"{tool.get('name')}.{t.get('name')}" for t in inner]
        else:
            names.append(tool.get("name") or tool.get("type"))
    return names
