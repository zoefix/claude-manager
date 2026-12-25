"""Offline tests of licenses.py: `python3 -I -m unittest discover -s scripts/release -p 'test_*.py'`."""

import json
import re
import shutil
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import licenses  # noqa: E402

ROOT = Path(__file__).resolve().parents[2]


def package(name, expression, files=(), authors=()):
    return licenses.Package("crate", name, "1.0.0", expression, f"https://crates.io/crates/{name}/1.0.0",
                            list(files), authors)


class Expressions(unittest.TestCase):
    def test_a_package_is_used_under_every_alternative_made_of_accepted_licenses(self):
        self.assertEqual(licenses.license_ids("MIT OR Apache-2.0"), ["Apache-2.0", "MIT"])
        self.assertEqual(licenses.license_ids("MIT/Apache-2.0"), ["Apache-2.0", "MIT"])
        self.assertEqual(licenses.license_ids("Apache-2.0 OR GPL-2.0-only"), ["Apache-2.0"])
        self.assertEqual(licenses.license_ids("(Apache-2.0 OR MIT) AND BSD-3-Clause"),
                         ["Apache-2.0", "BSD-3-Clause", "MIT"])
        self.assertEqual(licenses.license_ids("Apache-2.0 WITH LLVM-exception OR MIT"), ["Apache-2.0", "MIT"])
        self.assertEqual(licenses.license_ids("ISC AND (Apache-2.0 OR ISC) AND MIT"), ["Apache-2.0", "ISC", "MIT"])

    def test_an_unknown_or_unreadable_license_stops_it(self):
        for expression, message in (("GPL-3.0-only", "GPL-3.0-only"), ("MIT AND GPL-2.0-only", "GPL-2.0-only"),
                                    ("Apache-2.0 WITH Classpath-exception-2.0", "Classpath"),
                                    ("MIT OR", "unreadable"), ("(MIT", "unreadable"), ("MIT and Zlib", "unreadable"),
                                    ("", "names no license"), (None, "names no license")):
            with self.subTest(expression=expression), self.assertRaisesRegex(licenses.Failure, message):
                licenses.license_ids(expression)

    def test_reads_the_lines_cargo_tree_prints(self):
        for line, wanted in (("serde v1.0.228", ("serde", "1.0.228", None)),
                             ("serde_derive v1.0.228 (proc-macro)", ("serde_derive", "1.0.228", None)),
                             ("russh v0.65.0 (/x/vendor/russh) (*)", ("russh", "0.65.0", "/x/vendor/russh")),
                             ("foo v0.1.0-rc.1 (proc-macro) (*)", ("foo", "0.1.0-rc.1", None))):
            match = licenses.TREE_LINE.fullmatch(line)
            self.assertEqual(match.group(1, 2, 3), wanted, line)


class Folder(unittest.TestCase):
    def setUp(self):
        self.folder = Path(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, self.folder)

    def write(self, relative, text):
        path = self.folder / relative
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text, encoding="utf-8")
        return path


class Files(Folder):
    def test_takes_license_and_notice_files_and_nothing_else(self):
        for name in ("LICENSE-MIT", "LICENSE_APACHE-2.0", "COPYING", "notice.txt", "LICENSES/MIT.txt", "license.rs",
                     "README.md", "src/LICENSE", "Licensed.txt", "UNLICENSE"):
            self.write(name, f"text of {name}\r\n\n")
        self.write("EMPTY-LICENSE", "")
        names = [name for name, _ in licenses.license_files(self.folder)]
        self.assertEqual(names, ["COPYING", "LICENSE-MIT", "LICENSES/MIT.txt", "LICENSE_APACHE-2.0", "UNLICENSE",
                                 "notice.txt"])
        self.assertEqual(dict(licenses.license_files(self.folder))["COPYING"], "text of COPYING")

    def test_a_package_without_files_gets_the_standard_texts_with_its_authors(self):
        made = package("objc2", "Zlib OR Apache-2.0 OR MIT", authors=["Mads <m@example.org>"])
        self.assertEqual([name for name, _ in made.standard], ["Apache-2.0", "MIT", "Zlib"])
        self.assertTrue(made.standard[1][1].startswith("MIT License"))
        with self.assertRaisesRegex(licenses.Failure, "no standard ISC text"):
            package("bare", "ISC")

    def test_every_accepted_license_a_package_without_files_uses_has_a_standard_text(self):
        texts = {path.stem for path in licenses.TEXTS.glob("*.txt")}
        self.assertLessEqual(texts, licenses.ACCEPTED)
        self.assertIn("Apache-2.0", texts)
        self.assertEqual((licenses.TEXTS / "Apache-2.0.txt").read_bytes(), (ROOT / "LICENSE").read_bytes())


class Rendering(Folder):
    def render(self, sections):
        self.write("LICENSE", "Apache License\n")
        self.write("NOTICE", "Claude Manager\n")
        return licenses.render(self.folder, sections)

    def test_texts_several_packages_carry_are_printed_once(self):
        shared = "Copyright (c) The Rust Project Developers\n\nPermission is hereby granted"
        text = self.render([("Rust crates", [
            package("zeta", "MIT", [("LICENSE-MIT", shared)]),
            package("alpha", "MIT OR Apache-2.0", [("LICENSE-MIT", shared), ("LICENSE-APACHE", "Copyright alpha")]),
            package("bare", "MIT", authors=["Someone"]),
        ])])
        self.assertEqual(text.count(shared), 1)
        self.assertEqual(text.count("Copyright alpha"), 1)
        self.assertLess(text.index("\nalpha 1.0.0\n"), text.index("\nbare 1.0.0\n"))
        self.assertLess(text.index("\nbare 1.0.0\n"), text.index("\nzeta 1.0.0\n"))
        self.assertIn("== LICENSE-MIT == the same as shared text 1, below", text)
        self.assertIn("The package carries no license file. Copyright: Someone.", text)
        self.assertIn("== MIT == the standard MIT text, below", text)
        self.assertIn("Rust crates (3)", text)
        self.assertTrue(text.index("Claude Manager\n") < text.index("Rust crates (3)"))

    def test_an_alternative_left_out_is_named(self):
        text = self.render([("Rust crates", [package("self_cell", "Apache-2.0 OR GPL-2.0-only", [("LICENSE", "x")])])])
        self.assertIn("License: Apache-2.0 OR GPL-2.0-only\nUsed under: Apache-2.0\n", text)

    def test_the_same_packages_give_the_same_file(self):
        sections = [("npm packages", [package("b", "ISC", [("LICENSE", "b")]),
                                      package("a", "MIT", [("LICENSE", "a")])])]
        self.assertEqual(self.render(sections), self.render(list(reversed(sections))))


class Downloaded(Folder):
    def test_codex_comes_with_its_notice_and_the_license(self):
        made = licenses.codex(ROOT)
        self.assertRegex(made.version, r"^\d+\.\d+\.\d+")
        self.assertTrue(made.origin.endswith("/rust-v" + made.version))
        files = dict(made.files)
        self.assertTrue(files["NOTICE"].startswith("OpenAI Codex\nCopyright 2025 OpenAI\n"))
        self.assertIn("Ratatui", files["NOTICE"])
        self.assertIn("Version 2.0, January 2004", files["LICENSE"])

    def test_a_notices_file_without_it_stops_the_script(self):
        self.write("THIRD-PARTY-NOTICES.md", "### OpenAI Codex\n\nNothing here.\n\n## More\n")
        with self.assertRaisesRegex(licenses.Failure, "no release or no NOTICE"):
            licenses.codex(self.folder)


class Npm(Folder):
    def package_folder(self, store_name, name, manifest):
        folder = self.folder / "node_modules/.pnpm" / store_name / "node_modules" / name
        self.write(folder.relative_to(self.folder) / "package.json", json.dumps({"name": name, **manifest}))
        return folder

    def link(self, at, target):
        at.parent.mkdir(parents=True, exist_ok=True)
        at.symlink_to(target)

    def test_follows_runtime_dependencies_through_pnpm_links(self):
        app = self.folder / "app"
        self.write("app/package.json", json.dumps({"dependencies": {"react-ui": "1.0.0"},
                                                   "devDependencies": {"vitest": "1"}}))
        ui = self.package_folder("react-ui@1.0.0", "react-ui", {
            "version": "1.0.0", "license": "(MIT)", "dependencies": {"clsx": "2"},
            "optionalDependencies": {"fsevents": "2"}, "peerDependencies": {"@types/react": "19"},
            "peerDependenciesMeta": {"@types/react": {"optional": True}}})
        self.write(ui.relative_to(self.folder) / "LICENSE", "Copyright react-ui")
        clsx = self.package_folder("clsx@2.1.1", "clsx", {"version": "2.1.1", "license": "MIT"})
        self.write(clsx.relative_to(self.folder) / "license", "Copyright clsx")
        self.package_folder("vitest@1.0.0", "vitest", {"version": "1.0.0", "license": "MIT"})
        self.link(app / "node_modules/react-ui", ui)
        self.link(ui.parent / "clsx", clsx)
        problems = []
        found = licenses.npm_packages(app, problems)
        self.assertEqual(problems, [])
        self.assertEqual(sorted((item.name, item.version, item.expression) for item in found),
                         [("clsx", "2.1.1", "MIT"), ("react-ui", "1.0.0", "MIT")])

    def test_a_missing_required_package_is_reported(self):
        app = self.folder / "app"
        self.write("app/package.json", json.dumps({"dependencies": {"gone": "1"}}))
        problems = []
        licenses.npm_packages(app, problems)
        self.assertEqual(len(problems), 1)
        self.assertIn("gone", problems[0])


class Builds(unittest.TestCase):
    """BUILDS must name what the release scripts build."""

    def read(self, relative):
        return (ROOT / relative).read_text(encoding="utf-8")

    def expanded(self):
        return {(target, name, tuple(flags)) for target, names, flags in licenses.BUILDS for name in names}

    def test_the_windows_release_programs(self):
        script = self.read("release.sh")
        command = re.search(r"cargo xwin build (.*?)--bins --features (\S+)\)", script, re.S)
        target = re.search(r"--target (\S+)", command.group(1)).group(1)
        names = re.findall(r"-p (\S+)", command.group(1))
        self.assertEqual(target, "x86_64-pc-windows-msvc")
        for name in names:
            self.assertIn((target, name, ("--features", command.group(2))), self.expanded())

    def test_the_macos_app_programs(self):
        justfile = self.read("justfile")
        bundle = re.search(r"^bundle:\n(.*?)\n\n", justfile, re.S | re.M).group(1)
        names = re.findall(r"-p (\S+)", re.search(r"cargo build --release (.*)", bundle).group(1))
        for name in names:
            self.assertIn(("aarch64-apple-darwin", name, ()), self.expanded())
        self.assertIn("-p cm-vmhelper --features helper", justfile)
        self.assertIn(("aarch64-apple-darwin", "cm-vmhelper", ("--features", "helper")), self.expanded())
        self.assertIn(("aarch64-apple-darwin", "cm-desktop", ("--features", "tauri/custom-protocol")), self.expanded())

    def test_the_linux_programs_of_both_platforms(self):
        assets = self.read("scripts/macos/vm-assets.sh").replace("\\\n", " ")
        command = r"cargo zigbuild --release --target (\S+)\s+-p (\S+) --bin \S+([^\n]*)"
        for target, name, flags in re.findall(command, assets):
            self.assertIn((target, name, tuple(flags.split())), self.expanded())
        package = self.read("scripts/windows/package.py")
        self.assertIn('"--target", "x86_64-unknown-linux-musl"', package)
        for call in re.findall(r"linux_build\((\"[^)]*)\)", package):
            name, *flags = [part.strip().strip('"') for part in call.split(",")]
            self.assertIn(("x86_64-unknown-linux-musl", name, tuple(flags)), self.expanded())


if __name__ == "__main__":
    unittest.main()
