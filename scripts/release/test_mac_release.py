"""scripts/release/macos.sh and release.sh's macOS steps, with stand-ins for xcrun (notarytool,
stapler), spctl, security and the build tools: notarizing strictly, --without-notarization, and
the notes that ask the users of the self-signed versions to reinstall."""

import json
from pathlib import Path
import subprocess
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[2]
TEAM = "6ZFGXDJSXR"

PRELUDE = """
set -euo pipefail
root=$1 tmp=$2 dry_run=$3 notarize=$4
prog=test version=0.1.59 target_dir=$tmp/target checking=0
windows_stage=$tmp/none windows_key=$tmp/none
source "$root/scripts/release/lib.sh"
source "$root/scripts/release/macos.sh"
source "$root/scripts/release/preflight.sh"
notarize_wait=$notarize
"""

XCRUN = """#!/bin/bash
printf '%s\\n' "$*" >>"$STUB_LOG"
case "$1 $2" in
    "notarytool history") exit "${NOTARY_HISTORY_EXIT:-0}" ;;
    "notarytool submit")
        [[ ${NOTARY_SUBMIT_EXIT:-0} == 0 ]] || { echo "upload failed" >&2; exit 1; }
        if [[ " $* " == *" --wait "* ]]; then
            printf '{"id":"aaaa-1111","status":"%s"}\\n' "${NOTARY_STATUS:-Accepted}"
        else
            printf '{"id":"bbbb-2222","message":"Successfully uploaded file"}\\n'
        fi ;;
    "notarytool info") printf '{"id":"%s","status":"In Progress"}\\n' "$3" ;;
    "notarytool log") exit 1 ;;
    "stapler staple") exit 0 ;;
    "stapler validate") exit "${STAPLED_EXIT:-0}" ;;
    *) exit 1 ;;
esac
"""

SPCTL = """#!/bin/bash
printf '%s\\n' "spctl $*" >>"$STUB_LOG"
printf '%b\\n' "$SPCTL_OUTPUT" >&2
exit "${SPCTL_EXIT:-0}"
"""

SECURITY = """#!/bin/bash
printf '  1) %s "Developer ID Application: Test (6ZFGXDJSXR)"\\n     1 valid identities found\\n' \\
    0123456789ABCDEF0123456789ABCDEF01234567
"""

DITTO = """#!/bin/bash
printf '%s\\n' "ditto $*" >>"$STUB_LOG"
: >"${@: -1}"
"""


def verdict(source, accepted=False, team=TEAM):
    status = "accepted" if accepted else "rejected"
    origin = f"\\norigin=Developer ID Application: Test ({team})" if team else ""
    return f"/x/Claude Manager.app: {status}\\nsource={source}{origin}"


class MacRelease(unittest.TestCase):
    def setUp(self):
        self.folder = Path(tempfile.mkdtemp(dir="/private/tmp", prefix="cm-mac-release."))
        self.addCleanup(subprocess.run, ["rm", "-rf", str(self.folder)])
        stubs = self.folder / "bin"
        stubs.mkdir()
        scripts = {"xcrun": XCRUN, "spctl": SPCTL, "security": SECURITY, "ditto": DITTO}
        for tool in ("just", "pnpm", "cargo", "cargo-zigbuild", "go", "codesign", "plutil"):
            scripts[tool] = "#!/bin/bash\nexit 0\n"
        for name, text in scripts.items():
            (stubs / name).write_text(text)
            (stubs / name).chmod(0o755)
        self.log = self.folder / "calls.log"
        self.app = self.folder / "Claude Manager.app"
        self.app.mkdir()
        self.zip = self.folder / "out/Claude-Manager-0.1.59-macos-arm64.zip"
        self.zip.parent.mkdir()
        self.zip.write_bytes(b"the release zip")
        self.record = self.folder / "out/Claude-Manager-0.1.59-macos-arm64-notarization.json"
        self.environment = {"PATH": f"{stubs}:/usr/bin:/bin", "HOME": str(self.folder), "STUB_LOG": str(self.log)}

    def run_script(self, script, dry_run=0, notarize=1, **variables):
        environment = dict(self.environment, **{key: str(value) for key, value in variables.items()})
        return subprocess.run(["bash", "-c", PRELUDE + script, "test", str(ROOT), str(self.folder), str(dry_run),
                               str(notarize)], capture_output=True, text=True, env=environment)

    def calls(self):
        return self.log.read_text().splitlines() if self.log.exists() else []

    def gatekeeper(self, output, notarize, dry_run=0, **variables):
        return self.run_script(f'check_gatekeeper "{self.app}"; echo "notarized=$mac_notarized"',
                               dry_run=dry_run, notarize=notarize, SPCTL_OUTPUT=output, **variables)

    def follow(self, dry_run=0, notarized=0, **variables):
        return self.run_script(f'mac_notarized={notarized}; follow_notarization "{self.zip}" "{self.record}"; echo done',
                               dry_run=dry_run, notarize=0, **variables)

    # ---- the strict path, unchanged ----

    def test_strict_notarizing_waits_staples_and_requires_the_ticket(self):
        result = self.run_script(f'notarize_app "{self.app}"; echo done', target_dir=self.folder,
                                 SPCTL_OUTPUT=verdict("Notarized Developer ID", accepted=True))
        self.assertEqual(result.returncode, 0, result.stderr)
        submits = [call for call in self.calls() if call.startswith("notarytool submit")]
        self.assertEqual(len(submits), 1)
        self.assertIn(" --wait ", f" {submits[0]} ")
        self.assertIn(f"stapler staple -q {self.app}", self.calls())

    def test_strict_check_still_requires_a_stapled_notarized_app(self):
        missing = self.gatekeeper(verdict("Notarized Developer ID", accepted=True), notarize=1, STAPLED_EXIT=1)
        self.assertEqual(missing.returncode, 1)
        self.assertIn("carries no notarization ticket", missing.stderr)
        unnotarized = self.gatekeeper(verdict("Unnotarized Developer ID"), notarize=1)
        self.assertEqual(unnotarized.returncode, 1)
        self.assertIn("does not accept", unnotarized.stderr)
        accepted = self.gatekeeper(verdict("Notarized Developer ID", accepted=True), notarize=1)
        self.assertEqual(accepted.returncode, 0, accepted.stderr)
        self.assertIn("notarized=1", accepted.stdout)

    def test_strict_follow_up_sends_nothing(self):
        result = self.run_script(f'follow_notarization "{self.zip}" "{self.record}"; echo done', notarize=1)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.calls(), [])
        self.assertFalse(self.record.exists())

    # ---- --without-notarization ----

    def test_opt_in_takes_developer_id_software_notarized_or_not_yet(self):
        pending = self.gatekeeper(verdict("Unnotarized Developer ID"), notarize=0)
        self.assertEqual(pending.returncode, 0, pending.stderr)
        self.assertIn("notarized=0", pending.stdout)
        self.assertIn("Apple has not notarized yet", pending.stderr)
        self.assertFalse([call for call in self.calls() if call.startswith("stapler")])
        answered = self.gatekeeper(verdict("Notarized Developer ID", accepted=True), notarize=0)
        self.assertEqual(answered.returncode, 0, answered.stderr)
        self.assertIn("notarized=1", answered.stdout)

    def test_opt_in_stops_for_any_other_verdict(self):
        for output in (verdict("no usable signature", team=None),
                       verdict("Unnotarized Developer ID", team="ABCDE12345"),
                       "/x/Claude Manager.app: rejected\nsource=Apple Development",
                       verdict("Developer ID", accepted=False),
                       ""):
            result = self.gatekeeper(output, notarize=0)
            self.assertEqual(result.returncode, 1, output)
            self.assertNotIn("notarized=", result.stdout, output)
            self.assertIn("Gatekeeper does not take", result.stderr, output)
        rehearsal = self.gatekeeper(verdict("no usable signature", team=None), notarize=0, dry_run=1)
        self.assertEqual(rehearsal.returncode, 0, rehearsal.stderr)
        self.assertIn("a real run stops here: Gatekeeper does not take", rehearsal.stderr)

    def test_opt_in_sends_the_zip_once_without_waiting_and_keeps_the_submission(self):
        first = self.follow()
        self.assertEqual(first.returncode, 0, first.stderr)
        submits = [call for call in self.calls() if call.startswith("notarytool submit")]
        self.assertEqual(submits, [f"notarytool submit {self.zip} --keychain-profile claude-manager-notary --output-format json"])
        self.assertFalse([call for call in self.calls() if call.startswith("stapler")])
        record = json.loads(self.record.read_text())
        self.assertEqual((record["id"], record["file"]), ("bbbb-2222", self.zip.name))
        self.assertIn("xcrun notarytool info bbbb-2222 --keychain-profile claude-manager-notary", first.stderr)
        again = self.follow()
        self.assertEqual(again.returncode, 0, again.stderr)
        self.assertEqual(len([call for call in self.calls() if call.startswith("notarytool submit")]), 1)
        self.assertIn("sent to Apple before as submission bbbb-2222", again.stderr)

    def test_opt_in_sends_nothing_for_a_notarized_app_or_in_a_dry_run(self):
        notarized = self.follow(notarized=1)
        self.assertEqual(notarized.returncode, 0, notarized.stderr)
        rehearsal = self.follow(dry_run=1)
        self.assertEqual(rehearsal.returncode, 0, rehearsal.stderr)
        self.assertIn("dry run: would send", rehearsal.stderr)
        self.assertEqual([call for call in self.calls() if call.startswith("notarytool")], [])
        self.assertFalse(self.record.exists())

    def test_opt_in_without_credentials_warns_and_still_requires_signing(self):
        result = self.follow(NOTARY_HISTORY_EXIT=1)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("is signed but not sent to Apple", result.stderr)
        self.assertFalse([call for call in self.calls() if call.startswith("notarytool submit")])
        self.assertFalse(self.record.exists())
        failed_upload = self.follow(NOTARY_SUBMIT_EXIT=1)
        self.assertEqual(failed_upload.returncode, 0, failed_upload.stderr)
        self.assertIn("was not sent to Apple", failed_upload.stderr)
        self.assertFalse(self.record.exists())
        # Before building: a missing profile only warns with the opt-in, and still stops without it.
        check = 'macos_prerequisites; echo "lacking=${#lacking[@]}"'
        opted = self.run_script(check, notarize=0, NOTARY_HISTORY_EXIT=1)
        self.assertEqual(opted.returncode, 0, opted.stderr)
        self.assertIn("lacking=0", opted.stdout)
        self.assertIn("will be signed but not sent to Apple", opted.stderr)
        strict = self.run_script(check, notarize=1, NOTARY_HISTORY_EXIT=1)
        self.assertEqual(strict.returncode, 1)
        self.assertIn("notarytool has no working credentials", strict.stderr)
        # The signing identity is required either way.
        unsigned = self.run_script(check, notarize=0, NOTARY_HISTORY_EXIT=1)
        self.assertNotIn("Developer ID Application certificate", unsigned.stderr)
        (Path(self.environment["PATH"].split(":")[0]) / "security").write_text("#!/bin/bash\nexit 0\n")
        missing = self.run_script(check, notarize=0, NOTARY_HISTORY_EXIT=1)
        self.assertIn("lacking=1", missing.stdout)

    def test_the_check_of_this_mac_lists_what_every_target_needs_beside_their_own(self):
        result = self.run_script("""
openssl=/usr/bin/false release_key=$tmp/none
macos_prerequisites() { lack "what the Mac app needs"; }
windows_prerequisites() { lack "what the Windows app needs"; }
check_only macos-arm64 windows-x64
""")
        self.assertEqual(result.returncode, 1, result.stderr)
        for lacked in ("missing: OpenSSL 3 at /usr/bin/false", "missing: what the Mac app needs",
                       "missing: what the Windows app needs", "missing: gh ", "4 missing (above)."):
            self.assertIn(lacked, result.stderr)

    def test_built_and_reused_artifacts_take_the_same_checks(self):
        release = (ROOT / "release.sh").read_text()
        checks = release[release.index("check_contents() {"):release.index("# Checks one artifact")]
        self.assertIn('check_mac_signer "$app" dev.zoe.claude-manager', checks)
        self.assertIn("check-signing.py\" --hardened --team", checks)
        self.assertIn('check_gatekeeper "$app"', checks)
        self.assertNotIn("check_notarized", checks)
        # The follow-up runs after every artifact is checked, built now or reused, not while building.
        after = release[release.index('    verify "$target"\ndone'):release.index("# ---- update patches ----")]
        self.assertIn('follow_notarization "$out/', after)
        build = release[release.index("build_macos() {"):release.index("build_windows() {")]
        self.assertIn('((!notarize_wait)) || notarize_app "$app"', build)
        self.assertNotIn('follow_notarization "', build)
        usage = subprocess.run(["bash", str(ROOT / "release.sh"), "--help"], capture_output=True, text=True)
        self.assertEqual(usage.returncode, 0)
        self.assertIn("--without-notarization", usage.stdout)

    # ---- the notes of the first Developer ID release ----

    def notes(self, previous, notes="-"):
        out = self.folder / "notes-macos.json"
        return self.run_script(f'mac_release_notes "{notes}" "{previous}" "{out}"'), out

    def test_users_of_the_self_signed_versions_are_asked_to_reinstall_once(self):
        draft = self.folder / "notes.json"
        draft.write_text(json.dumps({"zh-TW": "新功能\n• 一項", "en": "New\n• One thing"}, ensure_ascii=False))
        result, out = self.notes("0.1.58", draft)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(result.stdout.strip(), str(out))
        merged = json.loads(out.read_text())
        self.assertEqual(list(merged), ["zh-TW", "en"])
        self.assertTrue(merged["zh-TW"].startswith("新功能\n• 一項\n\nMac 版：0.1.58 以前請手動重新安裝一次"))
        self.assertIn("Claude-Manager-0.1.59-macos-arm64.zip", merged["en"])
        self.assertIn("Open Anyway", merged["en"])
        self.assertIn("「強制打開」", merged["zh-TW"])
        self.assertNotIn("{version}", out.read_text())
        # Once is enough, whatever runs it again.
        subprocess.run(["python3", "-I", str(ROOT / "scripts/release/release_notes.py"), "with-notice", str(out),
                        str(ROOT / "scripts/release/notes-macos-reinstall.json"), "0.1.59", str(self.folder / "twice.json")],
                       check=True)
        self.assertEqual(json.loads((self.folder / "twice.json").read_text()), merged)

    def test_without_notes_the_notice_comes_in_every_language(self):
        result, out = self.notes("0.1.40")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(list(json.loads(out.read_text())), ["zh-TW", "zh-CN", "en"])

    def test_later_releases_carry_the_notes_as_they_are(self):
        for previous in ("0.1.59", "0.2.0", ""):
            result, out = self.notes(previous, "-")
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual(result.stdout.strip(), "-", previous)
            self.assertFalse(out.exists(), previous)


if __name__ == "__main__":
    unittest.main()
