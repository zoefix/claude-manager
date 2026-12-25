"""The offline model as the official Claude Code hears it: Anthropic's Messages API on loopback."""
import json
import time

OTHERWISE = "That is all."


def texts(message):
    """What was said in a message, its reminders to the model too, and how many tools gave something back in it."""
    content = message.get("content") or []
    blocks = [{"type": "text", "text": content}] if isinstance(content, str) else content
    said = [block["text"].strip() for block in blocks if block.get("type") == "text"]
    return said, sum(block.get("type") == "tool_result" for block in blocks)


def last_said(body, find):
    """The last message with lines, those lines, and how often the tools gave something back since."""
    given = 0
    for message in reversed(body.get("messages") or []):
        if message.get("role") != "user":
            continue
        said, returned = texts(message)
        given += returned
        for text in said:
            entry = find(text)
            if entry:
                return text, entry, given
    return "", None, given


def block_of(does):
    """One step as a block of an answer: how it begins, its pieces, and why the answer ends."""
    if "call" in does:
        block = {"type": "tool_use", "id": f"toolu_{time.time_ns()}", "name": does["call"], "input": {}}
        return block, [{"type": "input_json_delta", "partial_json": json.dumps(does["with"])}], "tool_use"
    words = does["say"]
    pieces = [{"type": "text_delta", "text": words[at : at + 4]} for at in range(0, len(words), 4)]
    return {"type": "text", "text": ""}, pieces, "end_turn"


def message(body, content, reason):
    used = {"input_tokens": 11, "output_tokens": 7, "cache_creation_input_tokens": 0, "cache_read_input_tokens": 0}
    return {
        "id": f"msg_{time.time_ns()}", "type": "message", "role": "assistant", "model": body.get("model"),
        "content": content, "stop_reason": reason, "stop_sequence": None, "usage": used,
    }


def whole(body, does):
    """An answer in one piece, for who did not ask for a stream."""
    block, pieces, reason = block_of(does)
    if "call" in does:
        block["input"] = does["with"]
    else:
        block["text"] = "".join(piece["text"] for piece in pieces)
    return message(body, [block], reason)


def events(body, does):
    """The same as a stream: each event, and how long it lets wait."""
    block, pieces, reason = block_of(does)
    yield 0, {"type": "message_start", "message": message(body, [], None)}
    yield 0, {"type": "content_block_start", "index": 0, "content_block": block}
    for piece in pieces:
        yield 0.03, {"type": "content_block_delta", "index": 0, "delta": piece}
    yield 0, {"type": "content_block_stop", "index": 0}
    ends = {"stop_reason": reason, "stop_sequence": None}
    yield 0, {"type": "message_delta", "delta": ends, "usage": {"output_tokens": 7}}
    yield 0, {"type": "message_stop"}
