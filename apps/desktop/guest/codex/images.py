"""The images of a conversation's messages, as files the app-server reads by their path.

Sent after outbox.py, ahead of pictures.py, as one program. Every relay has a folder of its own in
IMAGES_HOME, made for its first image and removed as it ends, and holds a lock on it meanwhile:
that is how a later relay knows the folders of those that were killed, and the one that takes its
place that it is still ending. Only files written here are ever removed.
"""

import base64
import contextlib
import fcntl
import os
import re
import time

IMAGES_HOME = "codex-images"
MAX_STORED_IMAGE = 8 * 1024 * 1024
MAX_IMAGES_OPEN = 16
MAX_IMAGE_FOLDERS = 1000
FOLDER_TRIES = 10
FOLDER_RETRY_S = 0.02
FOLDERS_BESIDE = 3
IMAGE_KEY = re.compile(r"[0-9A-Za-z_-]{1,64}")
IMAGE_FILE = re.compile(r"[0-9A-Za-z_-]{1,64}\.(?:png|jpg|gif|webp)")
# By media type: a file's ending, and how such a file starts. The app-server says nothing of an
# image it cannot read; only the model would hear.
IMAGE_KINDS = {
    "image/png": ("png", re.compile(rb"\x89PNG\r\n\x1a\n")),
    "image/jpeg": ("jpg", re.compile(rb"\xff\xd8\xff")),
    "image/gif": ("gif", re.compile(rb"GIF8[79]a")),
    "image/webp": ("webp", re.compile(rb"RIFF....WEBP", re.DOTALL)),
}


class BadImage(Exception):
    """Why an image cannot be stored, in one word."""


def stands_at(folder, path):
    """Whether `path` still names the open `folder`."""
    try:
        return os.path.samestat(os.fstat(folder), os.lstat(path))
    except FileNotFoundError:
        return False


def locked_folder(path):
    """The folder at `path`, open and locked; None when somebody holds it, or it is none of ours."""
    folder = os.open(path, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW)
    try:
        if os.fstat(folder).st_uid == os.getuid():
            fcntl.flock(folder, fcntl.LOCK_EX | fcntl.LOCK_NB)
            # Whoever held it may have removed it meanwhile.
            if stands_at(folder, path):
                return folder
    except BlockingIOError:
        pass
    except BaseException:
        os.close(folder)
        raise
    os.close(folder)
    return None


def made_folder(path):
    """The folder at `path`, made if it is missing, open and locked; None while somebody holds it."""
    # Another relay that sweeps may take a folder this new for one nobody has.
    for _ in range(FOLDER_TRIES):
        os.makedirs(path, mode=0o700, exist_ok=True)
        with contextlib.suppress(FileNotFoundError):
            folder = locked_folder(path)
            if folder is not None:
                return folder
        time.sleep(FOLDER_RETRY_S)
    return None


def remove_images(path):
    """Removes a folder of images nobody holds: the files named as those here are, then the folder
    unless something else is in it."""
    folder = locked_folder(path)
    if folder is None:
        return
    try:
        for name in os.listdir(folder):
            if IMAGE_FILE.fullmatch(name):
                with contextlib.suppress(OSError):
                    os.unlink(name, dir_fd=folder)
        os.rmdir(path)
    finally:
        os.close(folder)


class Images:
    def __init__(self, path):
        """`path`: this relay's folder, directly in one named IMAGES_HOME; None stores nothing."""
        self.path = path if path and os.path.basename(os.path.dirname(path)) == IMAGES_HOME else None
        # The folder that is open, and where: `path`, or one beside it.
        self.folder, self.place = None, None
        # By key: (the file's name, how it has to start, how much of it there is).
        self.open = {}

    def make_folder(self):
        if self.path is None:
            raise BadImage("folder")
        if self.folder is not None and not stands_at(self.folder, self.place):
            # Somebody cleared the caches: the next image needs it all the same.
            os.close(self.folder)
            self.folder = None
        if self.folder is not None:
            return self.folder
        # The relay before this one has its folder for as long as it takes to end, which can be
        # seconds: one beside it does as well.
        for number in range(1 + FOLDERS_BESIDE):
            self.place = f"{self.path}-{number}" if number else self.path
            self.folder = made_folder(self.place)
            if self.folder is not None:
                return self.folder
        raise BadImage("folder")

    def add(self, command):
        """One piece of an image: its path once it is whole, else None."""
        key, offset = command["id"], command.get("offset", 0)
        kind = IMAGE_KINDS.get(command.get("media"))
        if kind is None:
            raise BadImage("media")
        try:
            data = base64.b64decode(command.get("data"), validate=True)
        except (TypeError, ValueError):
            raise BadImage("data") from None
        folder = self.make_folder()
        name = f"{key}.{kind[0]}"
        if offset == 0:
            # From the start: whatever was there under this key was not taken, or is sent again.
            with contextlib.suppress(FileNotFoundError):
                os.unlink(name, dir_fd=folder)
            if len(self.open) >= MAX_IMAGES_OPEN:
                raise BadImage("busy")
            self.open[key] = 0
        if type(offset) is not int or self.open.get(key) != offset:
            raise BadImage("offset")
        if offset + len(data) > MAX_STORED_IMAGE:
            raise BadImage("size")
        flags = os.O_RDWR | os.O_APPEND | os.O_NOFOLLOW | (os.O_CREAT | os.O_EXCL if offset == 0 else 0)
        with os.fdopen(os.open(name, flags, 0o600, dir_fd=folder), "ab+") as file:
            file.write(data)
            self.open[key] = offset + len(data)
            if command.get("isLast") is not True:
                return None
            file.seek(0)
            if not kind[1].match(file.read(16)):
                raise BadImage("content")
        del self.open[key]
        return os.path.join(self.place, name)

    def store(self, command):
        """The answer to a `store_image`: None while more of the image is to come, or for a piece
        of one that already failed."""
        key = command.get("id")
        if not isinstance(key, str) or not IMAGE_KEY.fullmatch(key):
            return None
        if command.get("offset", 0) != 0 and key not in self.open:
            return None
        try:
            path = self.add(command)
        except BadImage as error:
            reason = str(error)
        except OSError:
            reason = "disk"
        else:
            return None if path is None else {"type": "image_stored", "id": key, "path": path}
        self.open.pop(key, None)
        return {"type": "image_failed", "id": key, "reason": reason}

    def remove(self):
        if self.folder is not None:
            os.close(self.folder)
            self.folder = None
            with contextlib.suppress(OSError):
                remove_images(self.place)

    def sweep(self):
        """Removes the folders of relays that were killed."""
        if self.path is None:
            return
        home = os.path.dirname(self.path)
        if os.path.islink(home):
            # What it leads to may be a folder of anybody's.
            return
        with contextlib.suppress(OSError):
            for name in sorted(os.listdir(home))[:MAX_IMAGE_FOLDERS]:
                path = os.path.join(home, name)
                if path != self.path:
                    with contextlib.suppress(OSError):
                        remove_images(path)
