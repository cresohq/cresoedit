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
        self.assertEqual(check.consistency_errors(GOOD, "3.1.0"), [])

    def test_workflow_ref_must_match(self):
        files = {**GOOD, "release.yml": "  CRESOEDIT_REF: v3.0.0"}
        self.assertEqual(len(check.consistency_errors(files, "3.1.0")), 1)

    def test_missing_mention_fails(self):
        files = {**GOOD, "README.md": "nothing"}
        self.assertEqual(len(check.consistency_errors(files, "3.1.0")), 1)

    def test_tag_newer_than_workspace_fails(self):
        self.assertEqual(len(check.consistency_errors(GOOD, "3.0.5")), 1)

    def test_real_template_is_consistent(self):
        self.assertEqual(check.consistency_errors(check.read_files(), check.workspace_version()), [])


if __name__ == "__main__":
    unittest.main()
