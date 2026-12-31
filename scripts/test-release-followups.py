#!/usr/bin/env python3
"""Tests for release-followups.py. Run with python3 -I."""

import contextlib
import importlib.util
import io
import json
import re
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SPEC = importlib.util.spec_from_file_location("release_followups", ROOT / "scripts" / "release-followups.py")
followups = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(followups)

URL = "https://github.com/cresohq/cresoedit/releases/download"


CASK = """cask "cresoedit" do
  version "3.5.0"
  sha256 "{sha}"

  url "https://github.com/cresohq/cresoedit/releases/download/v#{{version}}/CresoEdit-v#{{version}}-macOS-arm64.zip"
end
""".format(sha="a" * 64)

NOTES = """### Note from the maintainer

Thanks for testing.

### Highlights

- First highlight.
- Second highlight
  that wraps.

### Fixes

- Not a highlight.
"""


class VersionTests(unittest.TestCase):
    def test_refuses_a_bad_version(self):
        for version in ("v3.6.0", "3.6", "3.6.0-beta"):
            with self.subTest(version=version), self.assertRaises(followups.FollowupError):
                followups.parse_version(version)


class CaskTests(unittest.TestCase):
    def test_sets_version_and_checksum(self):
        text, current = followups.update_cask(CASK, "3.6.0", "b" * 64)
        self.assertEqual(current, "3.5.0")
        self.assertIn('  version "3.6.0"\n', text)
        self.assertIn(f'  sha256 "{"b" * 64}"\n', text)
        self.assertIn("v#{version}/CresoEdit-v#{version}-macOS-arm64.zip", text)

    def test_never_moves_back(self):
        self.assertEqual(followups.update_cask(CASK, "3.5.0", "b" * 64), (CASK, "3.5.0"))
        self.assertEqual(followups.update_cask(CASK, "3.4.0", "b" * 64), (CASK, "3.5.0"))

    def test_refuses_a_bad_checksum(self):
        for sha in ("b" * 63, "B" * 64, "g" * 64):
            with self.subTest(sha=sha), self.assertRaises(followups.FollowupError):
                followups.update_cask(CASK, "3.6.0", sha)

    def test_refuses_an_unexpected_cask(self):
        with self.assertRaisesRegex(followups.FollowupError, "one version"):
            followups.update_cask(CASK.replace('  version "3.5.0"\n', ""), "3.6.0", "b" * 64)


class FormulaTests(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name)
        self.formula = self.root / "tap" / "Formula" / "cresocli.rb"

    def write_sums(self, version):
        sums = {}
        for digit, package in enumerate(followups.FORMULA_PACKAGES.values(), start=1):
            name = package.format(v=version)
            sums[name] = str(digit) * 64
            (self.root / f"{name}.sha256").write_text(f"{sums[name]}  {name}\n", encoding="utf-8")
        return sums

    def update(self, version):
        with contextlib.redirect_stdout(io.StringIO()) as out:
            followups.main(["formula", version, str(self.root), str(self.formula)])
        return out.getvalue()

    def test_the_first_release_creates_the_formula(self):
        sums = self.write_sums("3.6.0")
        self.update("3.6.0")
        text = self.formula.read_text(encoding="utf-8")
        self.assertIn('  version "3.6.0"\n', text)
        self.assertNotRegex(text, r"@[A-Z0-9_]+@")
        # Each address is followed by the checksum of exactly that file.
        found = re.findall(r'url "([^"]+)"\n\s+sha256 "([0-9a-f]{64})"', text)
        self.assertEqual(dict(found), {f"{URL}/v3.6.0/{name}": sha for name, sha in sums.items()})

    def test_moves_forward_and_never_back(self):
        self.write_sums("3.9.0")
        self.write_sums("3.10.0")
        self.update("3.9.0")
        self.update("3.10.0")
        text = self.formula.read_text(encoding="utf-8")
        self.assertIn('  version "3.10.0"\n', text)
        self.assertNotIn("3.9.0", text)
        for version in ("3.9.0", "3.10.0"):
            self.assertIn("left unchanged", self.update(version))
        self.assertEqual(self.formula.read_text(encoding="utf-8"), text)

    def test_the_old_name_leads_to_the_new_formula(self):
        self.write_sums("3.6.0")
        tap = self.formula.parent.parent
        self.formula.parent.mkdir(parents=True)
        old = self.formula.with_name("creso.rb")
        old.write_text('class Creso < Formula\n  version "3.5.0"\nend\n', encoding="utf-8")
        readme = tap / "README.md"
        readme.write_text("## creso\n`brew install cresohq/tap/creso` cresohq/cresoedit\n", encoding="utf-8")
        self.update("3.6.0")
        self.assertFalse(old.exists())
        self.assertTrue(self.formula.exists())
        renames = tap / "formula_renames.json"
        self.assertEqual(json.loads(renames.read_text(encoding="utf-8")), {"creso": "cresocli"})
        self.assertEqual(
            readme.read_text(encoding="utf-8"),
            "## cresocli\n`brew install cresohq/tap/cresocli` cresohq/cresoedit\n",
        )

    def test_refuses_a_missing_or_foreign_checksum(self):
        self.write_sums("3.6.0")
        checksum = self.root / "cresocli-3.6.0-macos-arm64.tar.gz.sha256"
        checksum.write_text(f"{'a' * 64}  other.tar.gz\n", encoding="utf-8")
        with self.assertRaisesRegex(followups.FollowupError, "not a checksum of"):
            self.update("3.6.0")
        checksum.unlink()
        with self.assertRaises(OSError):
            self.update("3.6.0")
        self.assertFalse(self.formula.exists())

    def test_refuses_an_unexpected_formula_and_a_bad_version(self):
        self.write_sums("3.6.0")
        self.formula.parent.mkdir(parents=True)
        self.formula.write_text("class Cresocli < Formula\nend\n", encoding="utf-8")
        with self.assertRaisesRegex(followups.FollowupError, "one version line"):
            self.update("3.6.0")
        self.formula.unlink()
        with self.assertRaises(followups.FollowupError):
            followups.fill_formula("", "v3.6.0", {})


class ReleaseNotesTests(unittest.TestCase):
    # Python starts the `bash` of WSL there, and releases are published on Linux.
    @unittest.skipIf(sys.platform == "win32", "needs a real bash")
    def test_getting_started_matches_the_changelog(self):
        with tempfile.TemporaryDirectory() as folder:
            for path, download, guide in [
                ("CHANGELOG.md", "download", "getting-started.md"),
                ("mobile/CHANGELOG.md", "phone", "remote-companion.md#pairing-a-device"),
            ]:
                with self.subTest(path=path):
                    changelog = Path(folder) / path
                    changelog.parent.mkdir(exist_ok=True)
                    changelog.write_bytes(b"## 2\n### Highlights\n- New\n## 1\n- Old\n")
                    notes = subprocess.check_output(
                        ["bash", ROOT / "scripts/release-notes.sh", "2", changelog], encoding="utf-8"
                    )
                    body, footer = notes.split("\n---\n\n### 🚀 Getting started")
                    self.assertEqual(body.strip(), "### Highlights\n- New")
                    self.assertIn(f"https://edit.creso.dev/{download}/", footer)
                    self.assertIn(f"/docs/user/{guide}", footer)
                    self.assertEqual("updates.md" in footer, download == "download")
                    self.assertEqual(followups.highlights(notes), ["- New"])


class AnnouncementTests(unittest.TestCase):
    def test_lists_only_the_highlights(self):
        body = followups.announcement("3.6.0", NOTES)
        self.assertTrue(body.startswith("CresoEdit v3.6.0 is out.\n\n- First highlight.\n- Second highlight\n  that wraps.\n\n"))
        self.assertNotIn("Not a highlight", body)
        self.assertNotIn("Thanks for testing", body)
        self.assertIn("https://github.com/cresohq/cresoedit/releases/tag/v3.6.0", body)
        self.assertIn("brew install --cask cresohq/tap/cresoedit", body)

    def test_refuses_notes_without_highlights(self):
        with self.assertRaisesRegex(followups.FollowupError, "Highlights"):
            followups.announcement("3.6.0", "### Fixes\n\n- Something.\n")


if __name__ == "__main__":
    unittest.main()
