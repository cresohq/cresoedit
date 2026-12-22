#!/usr/bin/env python3
"""Tests for check-extension-template.py. Run with python3 -I."""

import importlib.util
import unittest
from pathlib import Path

SPEC = importlib.util.spec_from_file_location(
    "check_extension_template", Path(__file__).resolve().parent / "check-extension-template.py"
)
check = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(check)

GOOD = {
    "Cargo.toml": 'creso-extension-api = { git = "https://x", tag = "v3.1.0" }',
    "release.yml": "  CRESOEDIT_REF: v3.1.0",
    "README.md": "curl https://raw.githubusercontent.com/cresohq/cresoedit/v3.1.0/scripts/package-addon.py",
    "extension-api.md": 'creso-extension-api = { git = "https://x", tag = "v3.1.0" }',
}


class ConsistencyTest(unittest.TestCase):
    def test_matching_tags_pass(self):
        self.assertEqual(check.consistency_errors(GOOD, "3.1.0", "1.0.0"), [])

    def test_workflow_ref_must_match(self):
        files = {**GOOD, "release.yml": "  CRESOEDIT_REF: v3.0.0"}
        self.assertEqual(len(check.consistency_errors(files, "3.1.0", "1.0.0")), 1)

    def test_missing_mention_fails(self):
        files = {**GOOD, "README.md": "nothing"}
        self.assertEqual(len(check.consistency_errors(files, "3.1.0", "1.0.0")), 1)

    def test_tag_newer_than_workspace_fails(self):
        self.assertEqual(len(check.consistency_errors(GOOD, "3.0.5", "1.0.0")), 1)

    def test_real_template_is_consistent(self):
        self.assertEqual(check.consistency_errors(check.read_files(), check.workspace_version(), check.sdk_version()), [])


# After `sdk-release.py switch-template`: a crates.io requirement, the packager still from a tag.
CRATES_IO = {
    "Cargo.toml": 'creso-extension-api = "1.2.0"',
    "release.yml": "  CRESOEDIT_REF: v3.1.0",
    "README.md": "curl https://raw.githubusercontent.com/cresohq/cresoedit/v3.1.0/scripts/package-addon.py",
    "extension-api.md": 'creso-extension-api = "1.2.0"\n'
    "curl https://raw.githubusercontent.com/cresohq/cresoedit/v3.1.0/scripts/package-addon.py",
}


class CratesIoTest(unittest.TestCase):
    def errors(self, files, sdk="1.2.3"):
        return check.consistency_errors(files, "3.1.0", sdk)

    def test_matching_requirement_passes(self):
        self.assertEqual(self.errors(CRATES_IO), [])

    def test_table_form_passes(self):
        files = {**CRATES_IO, "Cargo.toml": 'creso-extension-api = { version = "1.2.0" }'}
        self.assertEqual(self.errors(files), [])

    def test_short_requirements_pass(self):
        for requirement in ("1", "1.2"):
            files = {
                **CRATES_IO,
                "Cargo.toml": f'creso-extension-api = "{requirement}"',
                "extension-api.md": CRATES_IO["extension-api.md"].replace("1.2.0", requirement),
            }
            self.assertEqual(self.errors(files), [], requirement)

    def test_requirement_newer_than_the_checkout_fails(self):
        self.assertEqual(len(self.errors(CRATES_IO, sdk="1.1.9")), 1)

    def test_older_major_stays_valid_until_the_new_one_is_published(self):
        self.assertEqual(self.errors(CRATES_IO, sdk="2.0.0"), [])

    def test_newer_major_fails(self):
        files = {
            **CRATES_IO,
            "Cargo.toml": 'creso-extension-api = "2"',
            "extension-api.md": CRATES_IO["extension-api.md"].replace("1.2.0", "2"),
        }
        self.assertEqual(len(self.errors(files)), 1)

    def test_operators_are_refused(self):
        files = {**CRATES_IO, "Cargo.toml": 'creso-extension-api = ">=1.0"'}
        self.assertTrue(self.errors(files))

    def test_docs_must_name_the_same_requirement(self):
        files = {**CRATES_IO, "extension-api.md": CRATES_IO["extension-api.md"].replace("1.2.0", "1.1.0")}
        self.assertEqual(len(self.errors(files)), 1)

    def test_packager_tags_must_match(self):
        files = {**CRATES_IO, "README.md": CRATES_IO["README.md"].replace("v3.1.0", "v3.0.0")}
        self.assertEqual(len(self.errors(files)), 1)

    def test_packager_tag_newer_than_workspace_fails(self):
        self.assertEqual(len(check.consistency_errors(CRATES_IO, "3.0.0", "1.2.3")), 1)

    def test_build_replaces_both_forms(self):
        for text in (GOOD["Cargo.toml"], CRATES_IO["Cargo.toml"]):
            self.assertEqual(check.DEPENDENCY.sub("X", text), "X")


if __name__ == "__main__":
    unittest.main()
