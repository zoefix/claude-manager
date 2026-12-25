"""Offline tests: `python3 -I -m unittest discover -s scripts/codex -p 'test_*.py'`."""

from pathlib import Path
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parent))
import bump  # noqa: E402
import official  # noqa: E402
import pin  # noqa: E402

SOURCE = bump.RELEASE.read_text(encoding="utf-8")
PACKAGES = [
    official.Package(machine, kind, 1_234_567 + at, f"{at}" * 64)
    for at, (machine, kind) in enumerate((machine, kind) for machine in official.MACHINES for kind in official.KINDS)
]


class Pin(unittest.TestCase):
    def test_another_release_and_back(self):
        there = pin.rewritten(SOURCE, "9.9.9", ["0.1.0", "0.2.0"], "https://example.com/9.9.9", PACKAGES, 501_000_000)
        self.assertEqual(pin.version(there), "9.9.9")
        self.assertEqual(pin.earlier(there), ["0.1.0", "0.2.0"])
        for line in (
            'pub(crate) const VERSION: &str = "9.9.9";',
            'pub(super) const EARLIER: &[&str] = &["0.1.0", "0.2.0"];',
            '    "https://example.com/9.9.9";',
            "pub(super) const UNPACKED_BYTES: u64 = 600_000_000;",
            '        bytes: 1_234_570,',
            f'        sha256: "{"3" * 64}",',
        ):
            self.assertIn(line, there.splitlines())
        # All that is between the constants stays.
        self.assertEqual([line for line in there.splitlines() if "//" in line and "https" not in line],
                         [line for line in SOURCE.splitlines() if "//" in line and "https" not in line])
        self.assertEqual(len(there.splitlines()), len(SOURCE.splitlines()))

    def test_many_earlier_releases_take_several_lines(self):
        versions = [f"0.18{at}.0" for at in range(9)]
        there = pin.rewritten(SOURCE, "9.9.9", versions, "https://example.com", PACKAGES, 1)
        self.assertEqual(pin.earlier(there), versions)
        self.assertLessEqual(max(map(len, there.splitlines())), 100)
        self.assertIn('    "0.188.0",\n];\n', there)

    def test_a_file_written_in_another_way_is_left_alone(self):
        with self.assertRaisesRegex(SystemExit, "written in another way"):
            pin.rewritten(SOURCE.replace("UNPACKED_BYTES", "UNPACKED"), "9.9.9", [], "https://example.com", PACKAGES, 1)


if __name__ == "__main__":
    unittest.main()
