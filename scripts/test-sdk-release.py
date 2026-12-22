#!/usr/bin/env python3
"""Tests for sdk-release.py. Run with python3 -I. Needs no network and no cargo."""

import gzip
import io
import runpy
import tarfile
import unittest
from pathlib import Path

sdk = runpy.run_path(str(Path(__file__).resolve().parent / "sdk-release.py"))

README = """
| Protocol | Constant | Version |
| --- | --- | --- |
| Commands | `extension::VERSION` | 1 |
| Sessions | `session::VERSION` | 2 |

Rust 1.90.0 or newer.
"""


def crate(files, top="creso-extension-api-1.0.0"):
    buffer = io.BytesIO()
    with tarfile.open(fileobj=buffer, mode="w:") as archive:
        for path, data in files.items():
            info = tarfile.TarInfo(f"{top}/{path}")
            info.size = len(data)
            archive.addfile(info, io.BytesIO(data))
    return gzip.compress(buffer.getvalue())


MANIFEST = b'[package]\nname = "x"\n[dependencies.serde]\nversion = "1.0.200"\n'
PACKAGE = {
    "Cargo.toml": MANIFEST,
    "Cargo.toml.orig": b"orig",
    "Cargo.lock": b"lock",
    ".cargo_vcs_info.json": b"{}",
    "src/lib.rs": b"pub fn a() {}",
}


class CheckTest(unittest.TestCase):
    def test_readme_matching_the_sources_passes(self):
        self.assertEqual(sdk["readme_errors"](README, "1.90.0", {"extension": 1, "session": 2}), [])

    def test_stale_protocol_version_fails(self):
        self.assertEqual(len(sdk["readme_errors"](README, "1.90.0", {"extension": 1, "session": 3})), 1)

    def test_stale_rust_version_fails(self):
        self.assertEqual(len(sdk["readme_errors"](README, "1.91.0", {"extension": 1})), 1)

    def test_protocol_versions_are_read_from_the_sources(self):
        versions = sdk["protocol_versions"]({"session": "//! x\npub const VERSION: u32 = 4;\n"})
        self.assertEqual(versions, {"session": 4})
        with self.assertRaises(ValueError):
            sdk["protocol_versions"]({"session": "const VERSION: u32 = 4;"})

    def test_manifest_rules(self):
        good = {"version": "1.0.0", "license": "MIT OR Apache-2.0", "include": []}
        self.assertEqual(sdk["manifest_errors"](good), [])
        self.assertEqual(len(sdk["manifest_errors"]({**good, "version": {"workspace": True}})), 1)
        self.assertEqual(len(sdk["manifest_errors"]({**good, "publish": False})), 1)
        self.assertEqual(len(sdk["manifest_errors"]({**good, "license": "GPL-3.0-or-later"})), 1)
        self.assertEqual(len(sdk["manifest_errors"]({"version": "1.0.0", "license": "MIT OR Apache-2.0"})), 1)

    def test_the_checkout_passes(self):
        self.assertEqual(sdk["check"](), [])


class StateTest(unittest.TestCase):
    def test_before_the_first_upload_nothing_is_published(self):
        publish, message = sdk["publish_state"](None, "1.0.0")
        self.assertFalse(publish)
        self.assertIn("first upload", message)

    def test_a_published_version_is_skipped(self):
        self.assertFalse(sdk["publish_state"](["0.9.0", "1.0.0"], "1.0.0")[0])

    def test_a_new_version_is_published(self):
        self.assertTrue(sdk["publish_state"](["1.0.0"], "1.0.1")[0])


class DifferencesTest(unittest.TestCase):
    def files(self, **changes):
        return sdk["crate_files"](crate({**PACKAGE, **changes}))

    def test_reads_paths_without_the_top_folder(self):
        self.assertEqual(self.files()["src/lib.rs"], b"pub fn a() {}")

    def test_same_sources_match(self):
        self.assertEqual(sdk["differences"](self.files(), self.files()), [])

    def test_generated_files_are_ignored(self):
        local = self.files(**{"Cargo.lock": b"other", ".cargo_vcs_info.json": b"{\"sha1\": 1}"})
        self.assertEqual(sdk["differences"](local, self.files()), [])

    def test_manifest_formatting_is_ignored(self):
        reformatted = b'[package]\nname = "x"\n\n[dependencies]\nserde = { version = "1.0.200" }\n'
        self.assertEqual(sdk["differences"](self.files(**{"Cargo.toml": reformatted}), self.files()), [])

    def test_changed_source_is_reported(self):
        changed = sdk["differences"](self.files(**{"src/lib.rs": b"pub fn b() {}"}), self.files())
        self.assertEqual(changed, ["src/lib.rs"])

    def test_added_file_is_reported(self):
        changed = sdk["differences"](self.files(**{"src/new.rs": b""}), self.files())
        self.assertEqual(changed, ["src/new.rs"])

    def test_changed_dependency_is_reported(self):
        manifest = MANIFEST.replace(b"1.0.200", b"1.0.228")
        changed = sdk["differences"](self.files(**{"Cargo.toml": manifest}), self.files())
        self.assertEqual(changed, ["Cargo.toml (dependencies, features, lints, edition, or rust-version)"])

    def test_inherited_edition_is_compared(self):
        manifest = MANIFEST.replace(b'name = "x"\n', b'name = "x"\nedition = "2027"\n')
        self.assertEqual(len(sdk["differences"](self.files(**{"Cargo.toml": manifest}), self.files())), 1)


class SwitchTest(unittest.TestCase):
    def test_switching_the_real_template_stays_consistent(self):
        template = sdk["template"]
        files = template["read_files"]()
        switched = sdk["switch"](files, "1.0.0")
        self.assertIn('creso-extension-api = "1.0.0"\n', switched["Cargo.toml"])
        self.assertNotIn("git =", switched["Cargo.toml"])
        self.assertNotIn('tag = "', switched["extension-api.md"])
        self.assertIn("cargo add creso-extension-api", switched["extension-api.md"])
        tag = sorted(template["referenced_tags"](files)["Cargo.toml"])[0]
        self.assertIn(f"| 1.0.0 | {tag} |", switched["extension-api.md"])
        self.assertEqual(switched["release.yml"], files["release.yml"])
        self.assertEqual(switched["README.md"], files["README.md"])
        errors = template["consistency_errors"](switched, template["workspace_version"](), "1.0.0")
        self.assertEqual(errors, [])

    def test_switching_twice_is_refused(self):
        switched = sdk["switch"](sdk["template"]["read_files"](), "1.0.0")
        with self.assertRaises(ValueError):
            sdk["switch"](switched, "1.0.0")


if __name__ == "__main__":
    unittest.main()
