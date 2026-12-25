"""What a model can answer, as events of the Responses API. Each entry is (seconds to wait, event)."""
import json


def created(rid):
    return {"type": "response.created", "response": {"id": rid}}


def usage(input_tokens=11, output_tokens=7, cached=0, reasoning=0):
    return {
        "input_tokens": input_tokens,
        "input_tokens_details": {"cached_tokens": cached},
        "output_tokens": output_tokens,
        "output_tokens_details": {"reasoning_tokens": reasoning},
        "total_tokens": input_tokens + output_tokens,
    }


def completed(rid, used=None):
    return {"type": "response.completed", "response": {"id": rid, "usage": used or usage()}}


def failed(rid, code, words):
    return {"type": "response.failed", "response": {"id": rid, "error": {"code": code, "message": words}}}


def incomplete(rid, reason):
    return {"type": "response.incomplete", "response": {"id": rid, "incomplete_details": {"reason": reason}}}


def done(item):
    return (0, {"type": "response.output_item.done", "item": item})


def message(text, item_id="msg", pause=0.01, by_word=True, phase=None):
    """Words that arrive one by one."""
    item = {"type": "message", "role": "assistant", "id": item_id, "content": []}
    if phase:
        item["phase"] = phase
    pieces = [w + " " for w in text.split(" ")] if by_word else [text]
    if by_word and pieces:
        pieces[-1] = pieces[-1][:-1]
    deltas = [(pause, {"type": "response.output_text.delta", "item_id": item_id, "delta": p}) for p in pieces]
    whole = {**item, "content": [{"type": "output_text", "text": text}]}
    return [(0, {"type": "response.output_item.added", "item": item})] + deltas + [done(whole)]


def reasoning(text, item_id="rs"):
    item = {"type": "reasoning", "id": item_id, "summary": []}
    whole = {**item, "summary": [{"type": "summary_text", "text": text}], "encrypted_content": "eA=="}
    return [
        (0, {"type": "response.output_item.added", "item": item}),
        (0, {"type": "response.reasoning_summary_part.added", "item_id": item_id, "summary_index": 0}),
        (0.01, {"type": "response.reasoning_summary_text.delta", "item_id": item_id, "delta": text,
                "summary_index": 0}),
        done(whole),
    ]


def call(call_id, name, args, namespace=None):
    item = {"type": "function_call", "call_id": call_id, "name": name, "arguments": json.dumps(args)}
    if namespace:
        item["namespace"] = namespace
    return [done(item)]


def custom(call_id, name, text):
    return [done({"type": "custom_tool_call", "call_id": call_id, "name": name, "input": text})]


def patch(call_id, text):
    return custom(call_id, "apply_patch", text)


def web_search(item_id, query):
    begun = {"type": "web_search_call", "id": item_id, "status": "in_progress"}
    ended = {**begun, "status": "completed", "action": {"type": "search", "query": query, "queries": [query]}}
    return [(0, {"type": "response.output_item.added", "item": begun}), (0.05, done(ended)[1])]
