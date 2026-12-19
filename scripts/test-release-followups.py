#!/usr/bin/env python3
"""Tests for release-followups.py. Run with python3 -I."""

import importlib.util
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SPEC = importlib.util.spec_from_file_location("release_followups", ROOT / "scripts" / "release-followups.py")
followups = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(followups)

URL = "https://github.com/cresohq/cresoedit/releases/download"


def link(version, name):
    name = name.format(v=version)
    return f"[`{name}`]({URL}/v{version}/{name})"


def readme(version):
    links = " ".join(link(version, name) for name in followups.README_FILES)
    return f"# CresoEdit\n\nNeeds macOS 13.0.0 or later.\n\n{links}\n\nSee the [latest release]({URL}/../latest).\n"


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


class ReadmeTests(unittest.TestCase):
    def test_moves_every_link_to_the_new_version(self):
        text, current = followups.update_readme(readme("3.5.0"), "3.6.0")
        self.assertEqual(current, "3.5.0")
        self.assertEqual(text, readme("3.6.0"))
        self.assertIn("macOS 13.0.0 or later", text)

    def test_the_real_readme_has_every_link(self):
        links = followups.readme_links((ROOT / "README.md").read_text(encoding="utf-8"))
        self.assertEqual(set(followups.README_FILES), set(links))
        self.assertEqual(len(set(links.values())), 1)

    def test_never_moves_back(self):
        for version in ("3.5.0", "3.4.9", "2.9.0"):
            with self.subTest(version=version):
                self.assertEqual(followups.update_readme(readme("3.5.0"), version), (readme("3.5.0"), "3.5.0"))

    def test_compares_versions_as_numbers(self):
        text, _ = followups.update_readme(readme("3.9.0"), "3.10.0")
        self.assertEqual(text, readme("3.10.0"))

    def test_refuses_a_missing_link(self):
        text = readme("3.5.0").replace(link("3.5.0", "cresoedit_{v}_arm64.deb"), "")
        with self.assertRaisesRegex(followups.FollowupError, "cresoedit_{v}_arm64.deb"):
            followups.update_readme(text, "3.6.0")

    def test_refuses_mixed_versions(self):
        text = readme("3.5.0").replace(link("3.5.0", "cresoedit_{v}_arm64.deb"), link("3.4.0", "cresoedit_{v}_arm64.deb"))
        with self.assertRaisesRegex(followups.FollowupError, "different versions"):
            followups.update_readme(text, "3.6.0")

    def test_refuses_a_link_to_another_file(self):
        text = readme("3.5.0").replace(f"{URL}/v3.5.0/cresoedit_3.5.0_arm64.deb", f"{URL}/v3.5.0/other.deb")
        with self.assertRaisesRegex(followups.FollowupError, "another file"):
            followups.update_readme(text, "3.6.0")

    def test_refuses_a_bad_version(self):
        for version in ("v3.6.0", "3.6", "3.6.0-beta"):
            with self.subTest(version=version), self.assertRaises(followups.FollowupError):
                followups.update_readme(readme("3.5.0"), version)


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
