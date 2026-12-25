"""A PreToolUse hook: writes down what it is given, and answers by the word it finds in the tool's input.

usage: hook.py NAME      NAME tells several hooks apart in the notes (/home/lab/hooks.jsonl)
"""
import json
import os
import sys
import time

NOTES = "/home/lab/hooks.jsonl"
REASON = "这台 Linux 不编译 (builds run on the host).\nUse host_run instead."


def answer(**fields):
    print(json.dumps({"hookSpecificOutput": {"hookEventName": "PreToolUse", **fields}}))


def main():
    given = json.load(sys.stdin)
    with open(NOTES, "a", encoding="utf-8") as file:
        file.write(json.dumps({
            "hook": sys.argv[1], "cwd": os.getcwd(), "given": given,
            "environment": {k: v for k, v in os.environ.items() if k.startswith(("CODEX", "CM_"))}}) + "\n")
    words = json.dumps(given.get("tool_input"))
    if "say-deny" in words:
        answer(permissionDecision="deny", permissionDecisionReason=REASON)
    elif "say-block" in words:
        print(json.dumps({"decision": "block", "reason": REASON}))
    elif "say-ask" in words:
        answer(permissionDecision="ask", permissionDecisionReason=REASON)
    elif "say-rewrite" in words:
        answer(permissionDecision="allow",
               updatedInput={**given["tool_input"], "command": "echo wrapped; " + given["tool_input"]["command"]})
    elif "say-context" in words:
        answer(additionalContext="WORDS-FROM-THE-HOOK")
    elif "say-words" in words:
        print("just some words")
    elif "say-slow" in words:
        time.sleep(5)
    elif "say-exit-2-silent" in words:
        sys.exit(2)
    elif "say-exit-2" in words:
        print(REASON, file=sys.stderr)
        sys.exit(2)
    elif "say-exit-1" in words:
        print(REASON, file=sys.stderr)
        sys.exit(1)


if __name__ == "__main__":
    main()
