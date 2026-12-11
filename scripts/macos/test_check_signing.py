"""check-signing.py: which entitlements each program may carry, and what --hardened demands, on a
small app bundle signed ad hoc here (no keychain involved)."""

import importlib.util
import plistlib
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

HERE = Path(__file__).resolve().parent
spec = importlib.util.spec_from_file_location("check_signing", HERE / "check-signing.py")
check = importlib.util.module_from_spec(spec)
spec.loader.exec_module(check)

CORE = "Contents/Resources/browser/Chromium.app"
HELPERS = CORE + "/Contents/Frameworks/Chromium Framework.framework/Versions/1/Helpers"
# The bundle tests keep the helpers out of a framework, which would need a program of its own.
SIGNED_HELPERS = CORE + "/Contents/Helpers"


class PolicyTests(unittest.TestCase):
    def test_each_program_gets_its_own_file_and_most_none(self):
        expected = {
            "Contents/MacOS/cm-sandbox": "qemu",
            "Contents/Resources/mcp/chrome-devtools/node": "node",
            CORE + "/Contents/MacOS/Chromium": "chromium",
            HELPERS + "/Chromium Helper (Renderer).app/Contents/MacOS/Chromium Helper (Renderer)": "chromium-jit",
            HELPERS + "/Chromium Helper (GPU).app/Contents/MacOS/Chromium Helper (GPU)": "chromium-jit",
            HELPERS + "/Chromium Helper (Aperitif Renderer).app/Contents/MacOS/Chromium Helper (Aperitif Renderer)":
                "chromium-jit",
            HELPERS + "/Chromium Helper.app/Contents/MacOS/Chromium Helper": None,
            HELPERS + "/Chromium Helper (Alerts).app/Contents/MacOS/Chromium Helper (Alerts)": None,
            HELPERS + "/chrome_crashpad_handler": None,
            "Contents/Resources/browser/libchrome_dll.dylib": None,
            "Contents/MacOS/claude-manager": "app",
            "Contents/MacOS/cm-daemon": None,
            "Contents/MacOS/xray": None,
            # The helper apps are copies of the app's program, without its microphone.
            "Contents/Helpers/Claude.app/Contents/MacOS/claude-manager": None,
            "Contents/Helpers/Chrome.app/Contents/MacOS/claude-manager": None,
            # A renderer helper anywhere else is not the core's.
            "Contents/Resources/Chromium Helper (Renderer).app/Contents/MacOS/Chromium Helper (Renderer)": None,
        }
        for path, name in expected.items():
            self.assertEqual(check.entitlements_file(path), name, path)

    def test_entitlement_files_grant_only_what_is_needed(self):
        granted = {name: check.expected_entitlements(path) for name, path in {
            "qemu": "Contents/MacOS/cm-sandbox", "node": "Contents/Resources/mcp/chrome-devtools/node",
            "app": "Contents/MacOS/claude-manager"}.items()}
        self.assertEqual(granted, {"qemu": {"com.apple.security.hypervisor": True},
                                   "node": {"com.apple.security.cs.allow-jit": True},
                                   "app": {"com.apple.security.device.audio-input": True}})


@unittest.skipUnless(sys.platform == "darwin" and shutil.which("codesign"), "needs macOS codesign")
class BundleTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.directory = tempfile.TemporaryDirectory()
        cls.program = Path(cls.directory.name) / "program"
        source = Path(cls.directory.name) / "program.c"
        source.write_text("int main(void) { return 0; }\n")
        subprocess.run(["xcrun", "clang", "-o", str(cls.program), str(source)], check=True, capture_output=True)

    @classmethod
    def tearDownClass(cls):
        cls.directory.cleanup()

    def setUp(self):
        self.work = tempfile.TemporaryDirectory()
        self.addCleanup(self.work.cleanup)
        self.app = Path(self.work.name) / "Claude Manager.app"
        self.bundle(self.app, "claude-manager", "dev.zoe.claude-manager")
        for name in ["cm-sandbox", "cm-daemon"]:
            self.copy(self.app / "Contents/MacOS" / name)
        self.copy(self.app / "Contents/Resources/mcp/chrome-devtools/node")
        self.bundle(self.app / CORE, "Chromium", "org.chromium.Chromium")
        self.bundle(self.app / SIGNED_HELPERS / "Chromium Helper (Renderer).app", "Chromium Helper (Renderer)",
                    "h.renderer")
        self.bundle(self.app / SIGNED_HELPERS / "Chromium Helper.app", "Chromium Helper", "h")
        self.bundle(self.app / "Contents/Helpers/Claude.app", "claude-manager", "dev.zoe.claude-manager.desktop")

    def copy(self, path):
        path.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(self.program, path)

    def bundle(self, path, executable, identifier):
        self.copy(path / "Contents/MacOS" / executable)
        (path / "Contents/Info.plist").write_bytes(plistlib.dumps(
            {"CFBundleExecutable": executable, "CFBundleIdentifier": identifier, "CFBundlePackageType": "APPL"}))

    def sign(self, path, entitlements=None, *options):
        command = ["codesign", "--force", "--sign", "-", "--timestamp=none", *options]
        if entitlements:
            command += ["--entitlements", str(check.ENTITLEMENTS / f"{entitlements}.entitlements")]
        subprocess.run(command + [str(path)], check=True, capture_output=True)

    def sign_all(self, *options, node="node"):
        self.sign(self.app / "Contents/MacOS/cm-sandbox", "qemu", *options)
        self.sign(self.app / "Contents/MacOS/cm-daemon", None, *options)
        self.sign(self.app / "Contents/Resources/mcp/chrome-devtools/node", node, *options)
        self.sign(self.app / SIGNED_HELPERS / "Chromium Helper (Renderer).app", "chromium-jit", *options)
        self.sign(self.app / SIGNED_HELPERS / "Chromium Helper.app", None, *options)
        self.sign(self.app / CORE, "chromium", *options)
        self.sign(self.app / "Contents/Helpers/Claude.app", None, *options)
        self.sign(self.app, "app", *options)

    def test_the_intended_entitlements_pass(self):
        self.sign_all()
        self.assertEqual(check.problems(self.app), [])

    def test_extra_missing_and_debugging_entitlements_are_named(self):
        self.sign_all()
        debuggable = Path(self.work.name) / "debug.entitlements"
        debuggable.write_bytes(plistlib.dumps({"com.apple.security.cs.allow-jit": True,
                                               "com.apple.security.get-task-allow": True}))
        node = self.app / "Contents/Resources/mcp/chrome-devtools/node"
        subprocess.run(["codesign", "--force", "--sign", "-", "--entitlements", str(debuggable), str(node)],
                       check=True, capture_output=True)
        self.sign(self.app / "Contents/MacOS/cm-sandbox")
        found = "\n".join(check.problems(self.app))
        self.assertIn("chrome-devtools/node: requests com.apple.security.get-task-allow", found)
        self.assertIn("cm-sandbox: entitlements [] instead of ['com.apple.security.hypervisor']", found)

    def test_hardened_needs_the_runtime_a_timestamp_and_a_team(self):
        self.sign_all()
        found = "\n".join(check.problems(self.app, hardened=True))
        for problem in ["claude-manager: no hardened runtime", "claude-manager: no secure timestamp",
                        "cm-daemon: Team ID not set, not one"]:
            self.assertIn(problem, found)
        self.sign_all("--options", "runtime")
        found = check.problems(self.app, hardened=True)
        self.assertFalse([line for line in found if "hardened runtime" in line])
        self.assertTrue(all("no secure timestamp" in line or "Team ID" in line for line in found))

    def test_the_helper_app_may_not_record_like_the_app(self):
        self.sign_all()
        self.sign(self.app / "Contents/Helpers/Claude.app", "app")
        self.sign(self.app, "app")
        found = check.problems(self.app)
        self.assertIn("Contents/Helpers/Claude.app/Contents/MacOS/claude-manager: entitlements "
                      "['com.apple.security.device.audio-input'] instead of []", found)
        self.assertFalse([line for line in found if line.startswith("Contents/MacOS/claude-manager:")])

    def test_an_unsigned_program_is_named(self):
        self.sign_all()
        self.copy(self.app / "Contents/MacOS/xray")
        # The linker signs what it links ad hoc.
        subprocess.run(["codesign", "--remove-signature", str(self.app / "Contents/MacOS/xray")], check=True)
        self.assertIn("Contents/MacOS/xray: is not signed", check.problems(self.app))


if __name__ == "__main__":
    unittest.main()
