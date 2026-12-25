"""What the release scripts do when GitHub does not answer (scripts/release/lib.sh ask_again), with a
stand-in gh and, for the public downloads, a server on 127.0.0.1."""

import http.server
from pathlib import Path
import re
import shlex
import socketserver
import subprocess
import tempfile
import threading
from types import SimpleNamespace
import unittest

ROOT = Path(__file__).resolve().parents[2]
SCRIPTS = [ROOT / "release.sh", *sorted((ROOT / "scripts/release").glob("*.sh"))]
REPO, TAG, COMMIT = "zoefix/claude-manager", "v9.9.9", "c0" * 20

# A pause is only noted.
PRELUDE = """
set -euo pipefail
root=$1 tmp=$2 dry_run=$3
prog=test
source "$root/scripts/release/lib.sh"
sleep() { echo "$1" >>"$tmp/pauses"; }
"""

# Notes each call and runs the line of $FAKE_GH/answers that is due.
GH = """#!/bin/bash
printf '%s\\n' "$*" >>"$FAKE_GH/asked"
answer="$(sed -n "$(grep -c '' "$FAKE_GH/asked")p" "$FAKE_GH/answers")"
eval "${answer:-echo 'gh: asked too often (HTTP 418)' >&2; exit 1}"
"""

EOF = 'Get "https://api.github.com/x": EOF'
BROKEN = f"echo {shlex.quote(EOF)} >&2; exit 1"
AGAIN = f"GitHub did not answer ({EOF}); asking again in 5 s"
NEVER = f"GitHub did not answer 4 times in a row ({EOF})"


def says(text):
    return f"printf '%s\\n' {shlex.quote(text)}"


def refused(status):
    return f"echo 'gh: said no (HTTP {status})' >&2; exit 1"


def page(status, body="{}"):
    """What `gh api -i` prints; it fails with the status when that is an error."""
    shown = f"printf 'HTTP/2.0 {status} x\\r\\nServer: github.com\\r\\n\\r\\n%s\\n' {shlex.quote(body)}"
    return shown if status < 400 else f"{shown}; {refused(status)}"


def steps(script, first, last):
    """The lines of <script> from the one that starts with <first> to before the one that is <last>."""
    lines = (ROOT / script).read_text().splitlines()
    start = next(number for number, line in enumerate(lines) if line.startswith(first))
    return "\n".join(lines[start:lines.index(last, start)]) + "\n"


class Answers(unittest.TestCase):
    def setUp(self):
        self.folder = Path(tempfile.mkdtemp())
        self.addCleanup(subprocess.run, ["rm", "-rf", str(self.folder)])
        (self.folder / "bin").mkdir()
        (self.folder / "bin/gh").write_text(GH)
        (self.folder / "bin/gh").chmod(0o755)

    def run_with(self, answers, script, dry_run=0):
        """<script> after lib.sh, with gh giving <answers> in turn; prints "after" when it got to its end."""
        for name in ("asked", "pauses"):
            (self.folder / name).unlink(missing_ok=True)
        (self.folder / "answers").write_text("".join(f"{answer}\n" for answer in answers))
        environment = {"PATH": f"{self.folder}/bin:/usr/bin:/bin", "HOME": str(self.folder),
                       "FAKE_GH": str(self.folder), "no_proxy": "127.0.0.1"}
        result = subprocess.run(["bash", "-c", f"{PRELUDE}{script}\necho after", "test", str(ROOT), str(self.folder),
                                 str(dry_run)], capture_output=True, text=True, env=environment)
        noted = {name: (self.folder / name).read_text().splitlines() if (self.folder / name).exists() else []
                 for name in ("asked", "pauses")}
        return SimpleNamespace(code=result.returncode, printed=result.stdout.splitlines(),
                               said=result.stderr.splitlines(), **noted)

    def assert_went_on(self, run, *printed, asked, pauses):
        self.assertEqual((run.code, run.printed), (0, [*printed, "after"]), run.said)
        self.assertEqual((len(run.asked), run.pauses), (asked, ["5"] * pauses), run.said)

    def assert_stopped(self, run, why, asked, pauses=0):
        self.assertEqual((run.code, run.said[-1]), (1, f"test: {why}"), run.said)
        self.assertNotIn("after", run.printed)
        self.assertEqual((len(run.asked), run.pauses), (asked, ["5"] * pauses), run.said)


class Questions(Answers):
    CHECK_COMMIT = f"check_commit {COMMIT}"

    def test_a_question_without_an_answer_is_asked_again(self):
        for lost, why in ((BROKEN, EOF), (f"echo half; {BROKEN}", EOF), (refused(502), "gh: said no (HTTP 502)")):
            run = self.run_with([lost, says("zoefix")], "github_value user .login")
            self.assert_went_on(run, "zoefix", asked=2, pauses=1)
            self.assertEqual(run.said, [f"GitHub did not answer ({why}); asking again in 5 s (2 of 4)"])
            self.assertEqual(run.asked, ["api user --jq .login"] * 2)

    def test_an_answer_that_broke_off_is_not_used(self):
        half = f"printf 'HTTP/2.0 200 x\\r\\n\\r\\nhalf'; {BROKEN}"
        run = self.run_with([half, page(200, "whole")], 'github_read x "$tmp/body"; cat "$tmp/body"')
        self.assert_went_on(run, "200", "whole", asked=2, pauses=1)
        self.assert_went_on(self.run_with([half] * 4, 'github_read x "$tmp/body"'), "000", asked=4, pauses=3)

    def test_every_question_about_the_commit_may_be_asked_again(self):
        run = self.run_with([BROKEN, page(200), BROKEN, BROKEN, says("main"), refused(503), says("behind")],
                            self.CHECK_COMMIT)
        self.assert_went_on(run, asked=7, pauses=4)
        self.assertEqual(run.said[1:3], [f"{AGAIN} (2 of 4)", f"{AGAIN} (3 of 4)"])

    def test_without_an_answer_the_run_stops_and_says_so(self):
        for script, first, what in (
                (self.CHECK_COMMIT, [], f"commit {COMMIT}"),
                (self.CHECK_COMMIT, [page(200)], f"whether commit {COMMIT} is on {REPO}'s default branch"),
                (self.CHECK_COMMIT, [page(200), says("main")], f"whether commit {COMMIT} is on {REPO}'s main branch"),
                ("check_identity", [], "who gh is signed in as"),
                (f"check_new_tag {TAG}", [], f"the tag {TAG}"),
                (f"check_tag {TAG} {COMMIT}", [], f"the tag {TAG}")):
            run = self.run_with(first + [BROKEN] * 4, script)
            self.assert_stopped(run, f"GitHub did not answer, so {what} could not be checked",
                                asked=len(first) + 4, pauses=3)
            self.assertEqual(run.said[-2], NEVER)
        for script, what in ((f"release_state {TAG} {COMMIT}", f"could not list the releases of {REPO}"),
                             (f"check_assets {TAG} draft {COMMIT}", f"could not read the release {TAG} from GitHub")):
            run = self.run_with([BROKEN] * 4, script)
            self.assert_stopped(run, f"{what} ({EOF})", asked=4, pauses=3)
            self.assertEqual(run.said[-2], NEVER)

    def test_a_dry_run_says_what_got_no_answer_and_goes_on(self):
        run = self.run_with([BROKEN] * 4, self.CHECK_COMMIT, dry_run=1)
        self.assert_went_on(run, asked=4, pauses=3)
        self.assertEqual(run.said[-1], "dry run: a real run stops here: GitHub did not answer, "
                                       f"so commit {COMMIT} could not be checked")

    def test_an_answer_is_taken_at_once_whatever_it_says(self):
        signed_out = "echo 'To get started with GitHub CLI, please run:  gh auth login' >&2; exit 4"
        may_not = ("which may not write releases (zoefix fengqing-git may); make one of them gh's active account "
                   "yourself, then run again")
        for script, answers, why in (
                (self.CHECK_COMMIT, [page(404)], f"commit {COMMIT} is not in {REPO} on GitHub (HTTP 404)"),
                (self.CHECK_COMMIT, [page(200), says("main"), says("diverged")],
                 f"commit {COMMIT} is not on {REPO}'s main branch (diverged)"),
                (self.CHECK_COMMIT, [page(200), says("main"), refused(404)],
                 f"commit {COMMIT} is not on {REPO}'s main branch (GitHub cannot compare them)"),
                (f"check_new_tag {TAG}", [page(200)], f"the tag {TAG} already exists in {REPO}"),
                (f"check_new_tag {TAG}", [page(403)], f"could not ask GitHub about the tag {TAG} (HTTP 403)"),
                (f"check_tag {TAG} {COMMIT}", [refused(404)], f"GitHub has no tag {TAG} on a commit"),
                ("check_identity", [says("someone-else")], f"gh is signed in as someone-else, {may_not}"),
                ("check_identity", [signed_out], f"gh is signed in as no one, {may_not}"),
                (f"release_state {TAG} {COMMIT}", [refused(403)],
                 f"could not list the releases of {REPO} (gh: said no (HTTP 403))"),
                (f"check_assets {TAG} draft {COMMIT}", ["echo 'release not found' >&2; exit 1"],
                 f"could not read the release {TAG} from GitHub (release not found)")):
            self.assert_stopped(self.run_with(answers, script), why, asked=len(answers))
        self.assert_went_on(self.run_with([page(404)], f"check_new_tag {TAG}"), asked=1, pauses=0)

    def test_what_writes_to_github_goes_out_once(self):
        for lost in (BROKEN, refused(502)):
            run = self.run_with([BROKEN, says("zoefix"), lost, says("written")],
                                f"github_write release edit {TAG} --draft=false")
            self.assertEqual((run.code, run.printed), (1, []), run.said)
            self.assertEqual(run.asked, ["api user --jq .login"] * 2 + [f"release edit {TAG} --draft=false"])
            self.assertEqual(run.pauses, ["5"])

    def test_the_scripts_only_ask_again_what_reads(self):
        asked = 0
        for path in SCRIPTS:
            for line in path.read_text().replace("\\\n", " ").splitlines():
                if "github_ask " not in line.split("#")[0]:
                    continue
                asked += 1
                self.assertRegex(line, r'\bgithub_ask "[^"]+" (api|release view) ', path.name)
                self.assertNotRegex(line, r"\s(-X|--method|-[fF]|--(raw-)?field|--input)\b", path.name)
        self.assertGreaterEqual(asked, 5)


class Steps(Answers):
    """The other scripts that ask, each run from its own lines."""

    def test_release_sh_checks_the_latest_release(self):
        check = f"tag={TAG}\n" + steps("release.sh", 'latest="$(latest_tag)"', "check_served")
        self.assert_went_on(self.run_with([BROKEN, says(TAG)], check), asked=2, pauses=1)
        self.assert_stopped(self.run_with([BROKEN] * 4, check),
                            "GitHub did not answer, so the latest release could not be checked", asked=4, pauses=3)
        self.assert_stopped(self.run_with([says("v9.9.8")], check), f"GitHub's latest release is not {TAG}", asked=1)

    def test_an_image_release_does_not_pass_for_not_the_latest_without_an_answer(self):
        script = "scripts/release/linux-image.sh"
        before = steps(script, "previous_latest=", 'state="$(release_state "$tag" "${commit:--}")"')
        self.assert_went_on(self.run_with([BROKEN, says("v9.9.8")], before + 'echo "$previous_latest"'), "v9.9.8",
                            asked=2, pauses=1)
        self.assert_stopped(self.run_with([BROKEN] * 4, before),
                            "GitHub did not answer, so the latest release could not be checked", asked=4, pauses=3)

        after = "tag=linux-image-1 previous_latest=v9.9.8\n" + steps(script, "if ! latest=", "check_served")
        self.assert_went_on(self.run_with([BROKEN, says("v9.9.8")], after), asked=2, pauses=1)
        self.assert_stopped(self.run_with([BROKEN] * 4, after),
                            "GitHub did not answer, so it is not known whether linux-image-1 became the latest release, "
                            "which it must not be: check on GitHub, and make v9.9.8 the latest again if so",
                            asked=4, pauses=3)
        run = self.run_with([says("linux-image-1"), says("zoefix"), "true"], after)
        self.assert_stopped(run, "GitHub made linux-image-1 the latest release; v9.9.8 was made the latest again",
                            asked=3)
        self.assertEqual(run.asked[-1], f"release edit v9.9.8 --repo {REPO} --latest")

    def test_the_check_of_this_mac_does_not_say_that_nobody_is_signed_in(self):
        check = """
openssl=/usr/bin/false release_key=$tmp/none
source "$root/scripts/release/preflight.sh"
prerequisites() { :; }
check_only macos-arm64 || true
"""
        run = self.run_with([BROKEN] * 4, check)
        self.assert_went_on(run, asked=4, pauses=3)
        self.assertIn("  note: GitHub did not answer, so who gh is signed in as could not be checked", run.said)
        self.assertNotIn("no one", " ".join(run.said))
        signed_out = self.run_with(["exit 4"], check)
        self.assertIn("  note: gh is signed in as no one; publishing on GitHub needs one of zoefix fengqing-git "
                      "(docs/release.md 〈金鑰與身分〉)", signed_out.said)

    def test_the_published_versions_are_asked_for_again(self):
        choose = """
publishing=1 version=0.1.80 target_dir=$tmp/target
source "$root/scripts/release/patches.sh"
tag_pointer() { echo "${1#v} file 1 digest"; }
choose_patch_sources macos-arm64
cat "$tmp/patch-sources-macos-arm64"
"""
        run = self.run_with([f"echo v0.1.70; {BROKEN}", "printf 'v0.1.79\\nv0.1.78\\n'"], choose)
        self.assert_went_on(run, "0.1.79", "0.1.78", asked=2, pauses=1)
        self.assert_stopped(self.run_with([BROKEN] * 4, choose),
                            f"could not list the releases of {REPO}; there are no macos-arm64 patches",
                            asked=4, pauses=3)


class Downloads(http.server.BaseHTTPRequestHandler):
    """Gives each request the next of the server's answers: a status, a body and how much of it is sent."""

    def do_GET(self):
        self.server.asked.append(self.path)
        status, body, sent = self.server.answers.pop(0) if self.server.answers else (418, b"", None)
        self.close_connection = True
        if status:
            self.send_response(status)
            self.send_header("Content-Length", str(len(body)))
            if status == 206:
                self.send_header("Content-Range", "bytes 0-0/1234")
            self.end_headers()
            self.wfile.write(body[:sent])

    def log_message(self, *arguments):
        pass


class PublicFiles(Answers):
    WHOLE, SILENT, BUSY, MISSING = (200, b"whole", None), (0, b"", None), (503, b"busy", None), (404, b"none", None)
    HALF = (200, b"x" * 4000, 3000)
    SIZED = (206, b"x", None)  # of 1234 bytes

    def setUp(self):
        super().setUp()
        self.server = socketserver.TCPServer(("127.0.0.1", 0), Downloads)
        self.addCleanup(self.server.server_close)
        threading.Thread(target=self.server.serve_forever, args=(0.01,), daemon=True).start()
        self.addCleanup(self.server.shutdown)
        self.site = f"http://127.0.0.1:{self.server.server_address[1]}"

    def download(self, answers, script, dry_run=0):
        self.server.answers, self.server.asked = list(answers), []
        run = self.run_with([], f"curl_proto==http url={self.site}/file download_base={self.site}\n{script}", dry_run)
        run.asked = self.server.asked
        return run

    def test_a_download_that_breaks_off_starts_over(self):
        run = self.download([self.SILENT, self.HALF, self.BUSY, self.WHOLE],
                            'fetch "$url" "$tmp/file"; cat "$tmp/file"; echo')
        self.assert_went_on(run, "200", "whole", asked=4, pauses=3)
        self.assertEqual(run.said, [f"GitHub did not answer ({self.site}/file: HTTP {code}); asking again in 5 s "
                                    f"({number} of 4)" for code, number in (("000", 2), ("000", 3), ("503", 4))])

    def test_a_download_that_always_breaks_off_is_no_answer(self):
        for lost in (self.HALF, self.BUSY):
            self.assert_went_on(self.download([lost] * 4, 'fetch "$url" "$tmp/file"'), "000", asked=4, pauses=3)

    def test_a_file_that_is_not_there_is_an_answer(self):
        self.assert_went_on(self.download([self.MISSING], 'fetch "$url" "$tmp/file"'), "404", asked=1, pauses=0)
        self.assert_went_on(self.download([self.MISSING], 'echo "[$(served_size "$url")]"'), "[]", asked=1, pauses=0)

    def test_a_served_size_is_asked_for_again(self):
        size = 'if size="$(served_size "$url")"; then echo "[$size]"; else echo "no answer"; fi'
        run = self.download([self.SILENT, self.BUSY, self.SIZED], size)
        self.assert_went_on(run, "[1234]", asked=3, pauses=2)
        self.assert_went_on(self.download([self.BUSY] * 4, size), "no answer", asked=4, pauses=3)
        self.assert_went_on(self.download([self.MISSING], size), "[]", asked=1, pauses=0)

    def test_a_file_just_published_is_waited_for_as_before(self):
        run = self.download([self.MISSING, self.SILENT, self.WHOLE], 'fetch_published "$url" "$tmp/file"')
        self.assert_went_on(run, asked=3, pauses=2)

    def test_a_linux_image_is_not_called_unpublished_without_an_answer(self):
        check = """
eval "$(sed -n '/^check_pinned_image() {/,/^}/p' "$root/release.sh")"
targets=(macos-arm64)
py() { echo "- - 20260101-1 -"; }
check_pinned_image
"""
        path = "/download/linux-image-20260101-1/components-macos-arm64.json"
        run = self.download([self.SILENT] * 4, check)
        self.assert_stopped(run, "GitHub did not answer, so whether the Linux image 20260101-1 is published for "
                                 "macos-arm64 could not be checked", asked=4, pauses=3)
        self.assertEqual(run.asked, [path] * 4)
        self.assert_stopped(self.download([self.MISSING], check),
                            f"the Linux image 20260101-1 is not published for macos-arm64 ({self.site}{path}: "
                            "HTTP 404); publish it first with scripts/release/linux-image.sh", asked=1)

    def test_a_linux_image_is_not_called_too_small_without_an_answer(self):
        check = """
eval "$(sed -n '/^check_pinned_image() {/,/^}/p' "$root/release.sh")"
targets=(macos-arm64)
open_document() { :; }
py() { if [[ $1 == pin ]]; then echo "- - 20260101-1 -"; else echo "image.tar $pinned"; fi; }
check_pinned_image
"""
        self.assert_went_on(self.download([self.WHOLE, self.SIZED], f"pinned=1234\n{check}"), asked=2, pauses=0)
        self.assert_stopped(self.download([self.WHOLE, *[self.SILENT] * 4], f"pinned=1234\n{check}"),
                            "GitHub did not answer, so the size of the Linux image image.tar could not be checked",
                            asked=5, pauses=3)
        for answer, size in ((self.SIZED, 1235), (self.MISSING, 1234)):
            self.assert_stopped(self.download([self.WHOLE, answer], f"pinned={size}\n{check}"),
                                f"the Linux image image.tar is not served at {size} bytes", asked=2)

    def assert_sizes_are_checked(self, before, script, names):
        """<script> asks for the size of each of the files <names>, 1234 bytes; stops, in a dry run too, at the
        first that is another or that it cannot learn."""
        self.assert_went_on(self.download([*before, *[self.SIZED] * len(names)], script),
                            asked=len(before) + len(names), pauses=0)
        for at, name in enumerate(names, len(before)):
            for lost, why, pauses in (([self.BUSY] * 4, "GitHub did not answer, so the size of {} could not be checked", 3),
                                      ([self.MISSING], "{} serves no bytes, not 1234", 0),
                                      ([self.WHOLE], "{} serves 5 bytes, not 1234", 0)):
                answers = [*[*before, *[self.SIZED] * len(names)][:at], *lost]
                for dry_run in (0, 1):
                    self.assert_stopped(self.download(answers, script, dry_run),
                                        why.format(f"{self.site}/download/{TAG}/{name}"), asked=len(answers), pauses=pauses)

    def test_what_was_published_is_not_called_too_small_without_an_answer(self):
        self.assert_sizes_are_checked([], f"""
eval "$(sed -n '/^check_served() {{/,/^}}/p' "$root/release.sh")"
tag={TAG} platforms=(windows-x64) targets=(macos-arm64) out=$tmp/out qemu_source_name=source licenses_name=licenses
artifact_name() {{ echo app; }}
mkdir -p "$out"
echo "1234 digest" >"$tmp/checked-macos-arm64"
echo "0.1.1 patch 1234 digest" >"$tmp/patches-macos-arm64.txt"
for name in source licenses; do head -c 1234 /dev/zero >"$out/$name"; done
check_served
""", ("app", "patch", "source", "licenses"))
        self.assert_sizes_are_checked([self.WHOLE], f"""
eval "$(sed -n '/^check_served() {{/,/^}}/p' "$root/scripts/release/linux-image.sh")"
tag={TAG} platforms=(macos-arm64) work=$tmp/work
open_document() {{ :; }}
mkdir -p "$work"
printf whole >"$work/components-macos-arm64.json"
echo "image.tar 1234" >"$tmp/served-macos-arm64"
check_served
""", ("image.tar",))

    def test_a_pointer_is_not_called_wrong_without_an_answer(self):
        choose = """
publishing=1 version=0.1.80 target_dir=$tmp/target CM_RELEASE_PATCH_TAGS=v0.1.79
source "$root/scripts/release/patches.sh"
choose_patch_sources macos-arm64
"""
        pointer = "the macos-arm64 pointer of v0.1.79"
        self.assert_stopped(self.download([self.SILENT] * 4, choose),
                            f"GitHub did not answer, so {pointer} could not be checked; no patch is made from it",
                            asked=4, pauses=3)
        for answer in (self.MISSING, self.WHOLE):
            self.assert_stopped(self.download([answer], choose),
                                f"{pointer} does not check out; no patch is made from it", asked=1)


if __name__ == "__main__":
    unittest.main()
