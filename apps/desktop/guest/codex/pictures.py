"""The pictures of a conversation's old messages, out of the app-server's own record of it.

Sent after images.py, ahead of leftovers.py, as one program. Of a picture the app-server tells
only the path, and the file there goes with the relay that stored it. What the model was shown
stays in the record, a line of JSON for each thing that happened: a message as the model got it,
then at once the same message as the app-server tells of it, which has its id and its turn's. A
conversation forked off another has in its record only what came after that, and names the other.
The record is the app-server's: it is only read, and nothing leaves here but the picture that was
asked for.
"""

import glob
import os
import re
import threading

RECORDS_HOME = "~/.codex"
RECORD_FOLDERS = ("sessions/*/*/*", "archived_sessions")
# Five of the largest pictures the app sends, as base64, and then some.
MAX_RECORD_LINE = 96 * 1024 * 1024
MAX_FORKS = 100
MAX_PICTURE_INDEX = 100
MAX_PICTURE_CHARS = 16 * 1024 * 1024
# Whole groups of base64, in a line the app keeps.
PICTURE_PIECE = 512 * 1024
MAX_PICTURES_READ = 4
PICTURE_DATA = re.compile(r"data:(image/(?:png|jpeg|gif|webp));base64,([A-Za-z0-9+/]+={0,2})")
# What the model is told ahead of a picture that came as a file.
PICTURE_PATH = re.compile(r'<image name=\[Image #\d+\] path="(.*)">', re.DOTALL)

picture_slots = threading.BoundedSemaphore(MAX_PICTURES_READ)
picture_turn = threading.Lock()


class NoPicture(Exception):
    """The record has no such picture, or none the app shows."""


def record_file(home, conversation):
    """Where the app-server keeps the conversation, set aside or not."""
    for folder in RECORD_FOLDERS:
        found = glob.glob(os.path.join(glob.escape(home), folder, f"rollout-*-{conversation}.jsonl"))
        if found:
            return max(found)
    raise NoPicture


def record_lines(file):
    """The lines of a record, empty for one too long to hold or still being written."""
    while line := file.readline(MAX_RECORD_LINE):
        is_whole = line.endswith(b"\n")
        yield line if is_whole else b""
        while line and not line.endswith(b"\n"):
            line = file.readline(MAX_RECORD_LINE)


def recorded(line):
    """What a line of a record tells."""
    payload = (parsed(line) or {}).get("payload")
    return payload if isinstance(payload, dict) else {}


def picture_parts(told, reference, index):
    """The pictures of a message and which of them is meant, when it is the message `reference`, the
    one that opened the turn of that id, or the one with the picture this app stored under that
    name; None for any other. Of a turn's messages the first told of opened it."""
    message = told.get("item") or {}
    if message.get("type") != "UserMessage":
        return None
    parts = [part for part in message["content"] if part.get("type") in ("local_image", "image")]
    if reference in (message.get("id"), told.get("turn_id")):
        return parts, index
    names = [os.path.splitext(os.path.basename(part.get("path") or ""))[0] for part in parts]
    return (parts, names.index(reference)) if reference in names else None


def shown_picture(said, parts, index):
    """What the model was shown of the picture at `index`. `said`: the message as the model got it."""
    if isinstance(parts[index].get("image_url"), str):
        return parts[index]["image_url"]
    # Each stands behind its path; one that could not be read has words in its place.
    for label, picture in zip(said, said[1:]):
        path = PICTURE_PATH.fullmatch(label.get("text") or "")
        if path and path.group(1) == parts[index]["path"]:
            return picture["image_url"]
    raise NoPicture


def find_picture(home, conversation, reference, index):
    marks = (f'"{reference}"'.encode(), f"/{reference}.".encode())
    for _ in range(MAX_FORKS):
        origin = said = None
        with open(record_file(home, conversation), "rb") as file:
            for number, line in enumerate(record_lines(file)):
                if number == 0:
                    origin = (recorded(line).get("history_base") or {}).get("thread_id")
                elif not line or b'"role":"user"' in line:
                    said = line
                elif any(mark in line for mark in marks):
                    found = picture_parts(recorded(line), reference, index)
                    if found is not None:
                        return shown_picture(recorded(said)["content"], *found)
        if origin is None:
            raise NoPicture
        conversation = origin
    raise NoPicture


def read_picture(home, conversation, reference, index):
    """One picture of an old message: its kind and its base64, checked before they go anywhere."""
    if not CODEX_ID.fullmatch(conversation) or not IMAGE_KEY.fullmatch(reference):
        raise NoPicture
    if type(index) is not int or not 0 <= index < MAX_PICTURE_INDEX:
        raise NoPicture
    picture = PICTURE_DATA.fullmatch(find_picture(home, conversation, reference, index))
    if picture is None or len(picture.group(2)) > MAX_PICTURE_CHARS:
        raise NoPicture
    return picture.groups()


def answer_picture(emit, command):
    request = command["requestId"]
    try:
        home = os.path.expanduser(RECORDS_HOME)
        # One after the other: the line of a message with several large ones is all in memory.
        with picture_turn:
            media, data = read_picture(home, command["id"], command["ref"], command["index"])
        pieces = range(0, len(data), PICTURE_PIECE)
        for start in pieces:
            piece = data[start : start + PICTURE_PIECE]
            emit({"type": "history_image_chunk", "requestId": request, "data": piece})
        emit({"type": "history_image_end", "requestId": request, "chunks": len(pieces), "mediaType": media})
    except (NoPicture, OSError, LookupError, TypeError, ValueError, AttributeError, MemoryError):
        # Nothing of what is in the record: the app has words of its own.
        emit({"type": "history_failed", "requestId": request})
    finally:
        picture_slots.release()


def start_picture(emit, command):
    """Answers on a thread of its own: a long record must not hold up what the person says."""
    request = command.get("requestId")
    if not isinstance(request, str) or not REQUEST_ID.fullmatch(request):
        return
    if not picture_slots.acquire(blocking=False):
        emit({"type": "history_failed", "requestId": request})
        return
    threading.Thread(target=answer_picture, args=(emit, command), daemon=True).start()
