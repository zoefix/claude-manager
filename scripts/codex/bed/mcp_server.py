"""A small MCP server over stdio, for the mcp scene. Extra tools come from the file named in MCP_EXTRA."""
import json
import os
import sys
import time

TOOLS = [
    {"name": "look", "description": "Reads one note.", "annotations": {"readOnlyHint": True},
     "inputSchema": {"type": "object", "properties": {"name": {"type": "string"}}, "required": ["name"]}},
    {"name": "save", "description": "Saves one note.",
     "inputSchema": {"type": "object", "properties": {"name": {"type": "string"}, "text": {"type": "string"}}}},
    {"name": "wipe", "description": "Deletes every note.",
     "annotations": {"destructiveHint": True, "title": "Wipe notes"},
     "inputSchema": {"type": "object", "properties": {}}},
    {"name": "broken", "description": "Always fails.", "annotations": {"readOnlyHint": True},
     "inputSchema": {"type": "object", "properties": {}}},
    {"name": "form", "description": "Asks the user something first.", "annotations": {"readOnlyHint": True},
     "inputSchema": {"type": "object", "properties": {}}},
    {"name": "picture", "description": "Gives a picture back.", "annotations": {"readOnlyHint": True},
     "inputSchema": {"type": "object", "properties": {}}},
    {"name": "slow", "description": "Reports how far it is.", "annotations": {"readOnlyHint": True},
     "inputSchema": {"type": "object", "properties": {}}},
]
DOT = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg=="
FORM = {
    "message": "Which name should the note carry?",
    "requestedSchema": {"type": "object", "required": ["name"], "properties": {
        "name": {"type": "string", "title": "Name", "description": "A short name"},
        "keep": {"type": "boolean", "title": "Keep it", "default": True},
        "colour": {"type": "string", "enum": ["red", "green"]}}},
}


def send(message):
    sys.stdout.write(json.dumps({"jsonrpc": "2.0", **message}) + "\n")
    sys.stdout.flush()


def tools():
    extra = os.environ.get("MCP_EXTRA")
    more = json.load(open(extra, encoding="utf-8")) if extra and os.path.exists(extra) else []
    return TOOLS + more


def text(words, **more):
    return {"content": [{"type": "text", "text": words}], **more}


def run(name, args, meta):
    if name == "look":
        return text(f"note {args.get('name')}: hello", structuredContent={"name": args.get("name"), "size": 5})
    if name == "broken":
        return text("no such note", isError=True)
    if name == "picture":
        return {"content": [{"type": "image", "data": DOT, "mimeType": "image/png"}]}
    if name == "slow":
        token = meta.get("progressToken")
        for at in (1, 2, 3):
            time.sleep(0.2)
            if token is not None:
                send({"method": "notifications/progress",
                      "params": {"progressToken": token, "progress": at, "total": 3, "message": f"step {at} of 3"}})
        return text("done slowly")
    if name == "form":
        send({"id": "form-1", "method": "elicitation/create", "params": FORM})
        for line in sys.stdin:
            answer = json.loads(line)
            if answer.get("id") == "form-1":
                return text("the user said " + json.dumps(answer.get("result") or answer.get("error")))
    return text(f"{name} done with {json.dumps(args)}")


def main():
    for line in sys.stdin:
        message = json.loads(line)
        number, method, params = message.get("id"), message.get("method"), message.get("params") or {}
        if number is None:
            continue
        if method == "initialize":
            send({"id": number, "result": {
                "protocolVersion": params.get("protocolVersion", "2025-06-18"),
                "capabilities": {"tools": {"listChanged": True}},
                "serverInfo": {"name": "notes", "title": "Notes", "version": "1"},
                "instructions": "Keeps small notes."}})
        elif method == "tools/list":
            send({"id": number, "result": {"tools": tools()}})
        elif method == "tools/call":
            args, meta = params.get("arguments") or {}, params.get("_meta") or {}
            send({"id": number, "result": run(params["name"], args, meta)})
        elif method == "ping":
            send({"id": number, "result": {}})
        else:
            send({"id": number, "error": {"code": -32601, "message": f"no {method}"}})


if __name__ == "__main__":
    main()
