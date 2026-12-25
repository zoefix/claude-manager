"""The rarer requests and items: an MCP server's own form and link, more permissions, pictures, web pages, and what
comes of each request when the client does not know its method.

Relied on by crates/cm-chat/src/codex/approval/mod.rs, crates/cm-chat/src/codex/approval/tool.rs,
crates/cm-chat/src/codex/rows/other.rs, crates/cm-chat/src/codex/conversation/lines.rs
"""
# alone: forty turns one after another, too close to the time limit when the processors are busy
import base64
import json
import os

from bed import model as fake
from bed.client import PATIENCE
from bed.events import call, custom, message, patch
from bed.scene import Scene

FOUND = {"output": "Found one page.", "results": [
    {"type": "text_result", "ref_id": {"turn_index": 0, "ref_type": "search", "ref_index": 0},
     "url": "https://example.com/page", "title": "A page", "snippet": "Some words of it"}]}
DOT = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg=="
SERVER = r'''
import json, sys

FIELDS = {"type": "object", "required": ["name", "size"], "properties": {
    "name": {"type": "string", "title": "Name", "description": "A short name", "minLength": 2, "maxLength": 20,
             "default": "kiwi"},
    "mail": {"type": "string", "title": "Address", "format": "email"},
    "day": {"type": "string", "format": "date"},
    "size": {"type": "integer", "title": "Size", "minimum": 1, "maximum": 9, "default": 3},
    "weight": {"type": "number", "minimum": 0.5},
    "keep": {"type": "boolean", "title": "Keep it", "default": True},
    "colour": {"type": "string", "enum": ["red", "green"]},
    "shade": {"type": "string", "enum": ["l", "d"], "enumNames": ["Light", "Dark"]},
    "shape": {"type": "string", "oneOf": [{"const": "o", "title": "Round"}, {"const": "x", "title": "Square"}]},
    "tags": {"type": "array", "items": {"type": "string", "enum": ["a", "b", "c"]}, "minItems": 1, "maxItems": 2},
    "extras": {"type": "array", "items": {
        "anyOf": [{"const": "p", "title": "Plain"}, {"const": "s", "title": "Striped"}]}}}}
LINK = {"mode": "url", "message": "Please sign in", "url": "https://example.com/sign-in", "elicitationId": "link-1"}
ASK = {
    "fields": {"mode": "form", "message": "Fill this in", "requestedSchema": FIELDS},
    "empty": {"message": "Shall I go on?", "requestedSchema": {"type": "object", "properties": {}}},
    "nested": {"mode": "form", "message": "Nested", "requestedSchema": {"type": "object", "properties": {
        "inner": {"type": "object", "properties": {"x": {"type": "string"}}}}}},
    "link": LINK,
}
TOOLS = [{"name": name, "description": name, "inputSchema": {"type": "object", "properties": {}},
          **({} if name == "save" else {"annotations": {"readOnlyHint": True}})}
         for name in [*ASK, "sign_in_first", "save"]]


def send(message):
    sys.stdout.write(json.dumps({"jsonrpc": "2.0", **message}) + "\n")
    sys.stdout.flush()


def ask(params):
    send({"id": "ask-1", "method": "elicitation/create", "params": params})
    for line in sys.stdin:
        answer = json.loads(line)
        if answer.get("id") == "ask-1":
            return answer.get("result") or answer.get("error")


for line in sys.stdin:
    message = json.loads(line)
    number, method, params = message.get("id"), message.get("method"), message.get("params") or {}
    if number is None:
        continue
    if method == "initialize":
        send({"id": number, "result": {"protocolVersion": params.get("protocolVersion"),
                                       "capabilities": {"tools": {}}, "serverInfo": {"name": "forms", "version": "1"}}})
    elif method == "tools/list":
        send({"id": number, "result": {"tools": TOOLS}})
    elif method == "tools/call" and params["name"] == "sign_in_first":
        send({"id": number, "error": {
            "code": -32042, "message": "Sign in first", "data": {"elicitations": [LINK]}}})
    elif method == "tools/call":
        got = ask(ASK[params["name"]]) if params["name"] in ASK else "saved"
        send({"id": number, "result": {"content": [{"type": "text", "text": "the server got " + json.dumps(got)}]}})
    else:
        send({"id": number, "result": {}})
'''
MCP = """
[mcp_servers.forms]
command = "python3"
args = ["-B", "/home/lab/forms_server.py"]
"""
SWITCHES = """supports_standalone_web_search = true
[features]
request_permissions_tool = true
exec_permission_approvals = true
standalone_web_search = true
default_mode_request_user_input = true
"""
MORE = {"reason": "The build needs it",
        "permissions": {"network": {"enabled": True}, "file_system": {"write": ["/home/lab/other"]}}}
NOTHING = {"network": None, "file_system": None}
UNKNOWN = {"error": {"code": -32601, "message": "not supported"}}
FORM = "mcpServer/elicitation/request"
PICTURE = ("imageView", "/home/lab/work/dot.png")
plain = fake.Model._handler


def with_search(model):
    """The bed's service, which also answers the address that standalone web search asks."""
    class Handler(plain(model)):
        def whole(self, status, body, headers=None):
            super().whole(status, FOUND if self.path.endswith("/alpha/search") else body, headers)
    return Handler


fake.Model._handler = with_search
s = Scene("engine_forms", model="gpt-5.5")
with open("/home/lab/forms_server.py", "w") as file:
    file.write(SERVER)
with open("/home/lab/work/dot.png", "wb") as file:
    file.write(base64.b64decode(DOT))


def granular(**off):
    return {"granular": {"sandbox_approval": True, "rules": True, "skill_approval": True, "request_permissions": True,
                         "mcp_elicitations": True, **off}}


def besides_words(items):
    return [item for item in items if item["type"] not in ("userMessage", "agentMessage")]


def use(title, client, th, parts, answer=None, asks=True, stop=False):
    """One turn in which the model calls something, which goes on to its end; or it is stopped with the question open.
    Gives what was asked, the items besides the words, and what the model was told in the end."""
    s.step(title)
    s.model.clear()
    s.model.reply(parts)
    s.model.reply(message("noted", "m"))
    since, _ = s.say(client, th, "go", wait=False)
    if not asks:
        client.until("turn/completed", since)
    question = client.question(PATIENCE if asks else 0.05)
    s.check(f"{title}: somebody is asked" if asks else f"{title}: nobody is asked", bool(question) == asks)
    if stop:
        client.result("turn/interrupt", {"threadId": th, "turnId": ""})
    elif question and "error" in answer:
        client.send({"id": question["id"], **answer})
    elif question:
        client.answer(question, answer)
    ended = client.until("turn/completed", since)
    s.same(f"{title}: the turn is interrupted" if stop else f"{title}: the turn goes on to its end",
           ended and ended["params"]["turn"]["status"], "interrupted" if stop else "completed")
    if stop:
        taken_back = client.until("serverRequest/resolved", since)
        s.same(f"{title}: the question is taken back", taken_back and taken_back["params"]["requestId"], question["id"])
    told = [item["output"] for item in s.asked()["input"] if "output" in item.get("type", "")]
    asked = {"method": question["method"], **question["params"]} if question else {}
    return asked, besides_words(s.items(client, since)), told[-1] if told else None


def got(items):
    """The answer that reached the MCP server."""
    return json.loads(items[0]["result"]["content"][0]["text"].removeprefix("the server got "))


def granted(told):
    """The permissions the model was told it has."""
    return json.loads(told)["permissions"]


def history(client, th):
    """The items besides the words, turn by turn."""
    page = client.result("thread/turns/list", {"threadId": th, "limit": 50, "itemsView": "full"})["data"]
    return [besides_words(turn["items"]) for turn in reversed(page)]


def mcp(name):
    return call("c-" + name, name, {}, namespace="mcp__forms")


def yes(**content):
    return {"action": "accept", "content": content or None, "_meta": None}


s.configure(more=MCP)
off = s.app("off")
ordinary = s.thread(off, approvalPolicy="on-request", sandbox="workspace-write")
filled = {"name": "plum", "size": 4, "keep": False, "colour": "red", "shade": "d", "shape": "x", "tags": ["a", "c"],
          "extras": ["p"]}
asked, items, _ = use("a form with every kind of field", off, ordinary, mcp("fields"), yes(**filled))
s.same("a form names its server, and has nothing that marks the approval of a tool",
       [asked[key] for key in ("method", "serverName", "mode", "_meta")], [FORM, "forms", "form", None])
s.same("what is answered to a form reaches the server", got(items), {"action": "accept", "content": filled})
use("the same form, sent back without what it requires", off, ordinary, mcp("fields"), yes(size="large"))
use("a form without fields: yes", off, ordinary, mcp("empty"), yes())
_, items, _ = use("a form without fields: cancelled", off, ordinary, mcp("empty"),
                  {"action": "cancel", "content": None, "_meta": None})
s.same("that a form was cancelled reaches the server, and the tool goes on", [got(items), items[0]["status"]],
       [{"action": "cancel"}, "completed"])
use("a form the protocol does not allow", off, ordinary, mcp("nested"), asks=False)
asked, _, _ = use("a link", off, ordinary, mcp("link"), yes())
s.same("a link is the same request in another mode, with its address",
       [asked[key] for key in ("method", "serverName", "mode", "_meta", "url")],
       [FORM, "forms", "url", None, "https://example.com/sign-in"])
use("a link: no", off, ordinary, mcp("link"), {"action": "decline", "content": None, "_meta": None})
_, items, _ = use("a tool that fails with `sign in first` (-32042)", off, ordinary, mcp("sign_in_first"), asks=False)
s.check("a tool that wants a sign-in first has failed, in the server's own words",
        items[0]["status"] == "failed" and "Sign in first" in items[0]["error"]["message"])
use("stopped while the form is open", off, ordinary, mcp("empty"), stop=True)
never = s.thread(off, approvalPolicy="never", sandbox="workspace-write")
_, items, _ = use("a form under never", off, never, mcp("empty"), asks=False)
s.same("under never the server hears a no to its form", got(items), {"action": "decline"})
quiet = s.thread(off, approvalPolicy=granular(mcp_elicitations=False), sandbox="workspace-write")
use("a form under granular without mcp_elicitations", off, quiet, mcp("empty"), asks=False)
_, items, _ = use("more permissions, nothing switched on", off, ordinary, call("p0", "request_permissions", MORE),
                  asks=False)
s.same("no item tells of request_permissions that nothing switched on", items, [])
_, items, _ = use("a picture from the disk", off, ordinary, call("v1", "view_image", {"path": "dot.png"}), asks=False)
s.same("the item of a picture has its path", [(item["type"], item["path"]) for item in items], [PICTURE])
_, items, _ = use("a picture that is not there", off, ordinary, call("v2", "view_image", {"path": "gone.png"}),
                  asks=False)
s.same("no item tells of a picture that is not there", items, [])
s.same("the history has the same items, but none of the call that was stopped",
       [[item["type"] for item in turn] for turn in history(off, ordinary)],
       [["mcpToolCall"]] * 8 + [[], [], ["imageView"], []])

s.configure(more=SWITCHES + MCP)
os.makedirs("/home/lab/other")
a = s.app()
th = s.thread(a, approvalPolicy="on-request", sandbox="workspace-write")
part = {"network": {"enabled": True}}
asked, _, told = use("more permissions: part of it, for this turn", a, th, call("p1", "request_permissions", MORE),
                     {"permissions": part, "scope": "turn"})
s.same("more permissions are a request of their own", asked["method"], "item/permissions/requestApproval")
s.same("only the permissions in the answer are granted", granted(told), {**NOTHING, **part})
use("more permissions: all of it, for this conversation", a, th, call("p2", "request_permissions", MORE),
    {"permissions": asked["permissions"], "scope": "session"})
_, items, _ = use("a command that needs what was granted", a, th,
                  call("p9", "exec_command", {"cmd": "touch /home/lab/other/new.txt"}), asks=False)
s.same("a command can use what was granted for the conversation", items[0]["exitCode"], 0)
no_more = {"permissions": {}, "scope": "turn"}
_, _, told = use("more permissions: none", a, th, call("p3", "request_permissions", MORE), no_more)
s.same("an answer without any permissions grants none", granted(told), NOTHING)
use("more permissions: stopped while it is open", a, th, call("p4", "request_permissions", MORE), stop=True)
asked, items, _ = use(
    "one command with more permissions", a, s.thread(a, approvalPolicy="on-request", sandbox="workspace-write"),
    call("p5", "exec_command", {
        "cmd": "touch /home/lab/more.txt", "sandbox_permissions": "with_additional_permissions",
        "justification": "May I write there?", "additional_permissions": {"file_system": {"write": ["/home/lab"]}}}),
    {"decision": "accept"})
s.same("one command with more permissions is asked about as a command, with the reason",
       [asked["method"], asked["reason"]],
       ["item/commandExecution/requestApproval", "May I write there?"])
s.same("what more a command wants is told apart", asked["additionalPermissions"]["fileSystem"]["write"], ["/home/lab"])
s.same("no rule for the next time is among the answers to such a command",
       asked["availableDecisions"], ["accept", "cancel"])
use("more permissions under granular", a, s.thread(a, approvalPolicy=granular(), sandbox="workspace-write"),
    call("p6", "request_permissions", MORE), no_more)
for title, policy, call_id in (("granular without request_permissions", granular(request_permissions=False), "p7"),
                               ("never", "never", "p8")):
    where = s.thread(a, approvalPolicy=policy, sandbox="workspace-write")
    _, _, told = use(f"more permissions under {title}", a, where, call(call_id, "request_permissions", MORE),
                     asks=False)
    s.same(f"nothing is granted under {title}", granted(told), NOTHING)

for title, args, query in (
        ("a search with results", {"search_query": [{"q": "codex app-server"}]}, "codex app-server"),
        ("two searches at once", {"search_query": [{"q": "one"}, {"q": "two"}]}, "one ..."),
        ("a page is opened", {"open": [{"ref_id": "https://example.com/page"}]}, "https://example.com/page"),
        ("words are looked for in a page", {"find": [{"ref_id": "turn0search0", "pattern": "words"}]}, "'words'")):
    _, items, _ = use(title, a, th, call("w1", "run", args, namespace="web"), asks=False)
    s.same(f"{title}: an item tells what it looks for, and what it found",
           [(item["type"], item["query"], item["results"]) for item in items], [("webSearch", query, FOUND["results"])])
program = s.thread(a, model="gpt-6.2-sol", approvalPolicy="on-request", sandbox="workspace-write")
_, items, _ = use("a search and a picture from a program", a, program, custom("x1", "exec", (
    'await tools.web__run({search_query: [{q: "codex app-server"}]});\nawait tools.view_image({path: "dot.png"});')),
    asks=False)
for title, found in (("a search and a picture from a program are the same items", items),
                     ("the history has the items of a program too", history(a, program)[0])):
    s.same(title, [(item["type"], item.get("query") or item.get("path")) for item in found],
           [("webSearch", "codex app-server"), PICTURE])

strict = s.thread(a, approvalPolicy="untrusted", sandbox="workspace-write")
QUESTION = {"questions": [{"id": "colour", "header": "Colour", "question": "Which colour?", "options": [
    {"label": "Red", "description": "Warm"}, {"label": "Blue", "description": "Cool"}]}]}
came = {}
for title, parts, where in (
        ("a command", call("n1", "exec_command", {"cmd": "touch n1.txt"}), strict),
        ("a file change", patch("n2", "*** Begin Patch\n*** Add File: n2.txt\n+x\n*** End Patch\n"), strict),
        ("an MCP tool", mcp("save"), th), ("a form", mcp("empty"), th), ("a link", mcp("link"), th),
        ("more permissions", call("n6", "request_permissions", MORE), th),
        ("a question to the user", call("n7", "request_user_input", QUESTION, namespace="message_user"), th)):
    came[title] = use(f"we do not know the method: {title}", a, where, parts, UNKNOWN)[1:]
s.step("what came of those")
s.same("a command whose request nobody knows has failed, a file change is declined",
       [came[title][0][0]["status"] for title in ("a command", "a file change")], ["failed", "declined"])
s.check("neither the command nor the file change is done then",
        not os.path.exists("n1.txt") and not os.path.exists("n2.txt"))
s.same("an MCP tool whose request nobody knows is refused, in the words the app knows",
       came["an MCP tool"][0][0]["error"]["message"],
       "user rejected MCP tool call")
s.same("a form and a link whose request nobody knows are declined",
       [got(came[title][0]) for title in ("a form", "a link")],
       [{"action": "decline"}] * 2)
s.same("no permissions are granted where nobody knows the request", granted(came["more permissions"][1]), NOTHING)
s.same("a question to the user whose request nobody knows has no answers",
       json.loads(came["a question to the user"][1]), {"answers": {}})
s.end()
