#!/usr/bin/env python3
"""Tests for prune-build-units.py."""

from __future__ import annotations

import os
import subprocess
import sys
import tempfile
import time
import unittest
from pathlib import Path

SCRIPT = Path(__file__).with_name("prune-build-units.py")


class PruneBuildUnits(unittest.TestCase):
    def setUp(self) -> None:
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.tree = Path(folder.name)
        self.build = self.tree / "debug" / "build"

    def unit(self, package: str, name: str, hours: float, written: float | None = None) -> Path:
        """A build whose folder is `hours` old and whose output was written `written` hours ago."""
        unit = self.build / package / name
        out = unit / "out"
        out.mkdir(parents=True)
        (out / "lib.rlib").write_text("x")
        for path, age in ((out, hours if written is None else written), (unit, hours)):
            stamp = time.time() - age * 3600
            os.utime(path, (stamp, stamp))
        return unit

    def prune(self, *options: str) -> int:
        command = [sys.executable, "-I", str(SCRIPT), *options, str(self.tree)]
        return int(subprocess.run(command, check=True, capture_output=True, text=True).stdout)

    def test_removes_only_old_builds_of_our_own_crates(self) -> None:
        old = self.unit("creso-core", "a", 72)
        new = self.unit("creso-core", "b", 1)
        rewritten = self.unit("creso-core", "c", 72, written=1)
        foreign = self.unit("serde", "d", 500)
        self.assertEqual(self.prune("--dry-run"), 1)
        self.assertTrue(old.exists())
        self.assertEqual(self.prune(), 1)
        self.assertFalse(old.exists())
        self.assertTrue(new.exists() and rewritten.exists() and foreign.exists())
        self.assertEqual(self.prune("--max-age-hours", "0.5"), 2)
        self.assertFalse(new.exists())

    def test_never_follows_links_and_accepts_a_missing_tree(self) -> None:
        self.assertEqual(self.prune(), 0)
        outside = self.tree / "outside" / "unit"
        outside.mkdir(parents=True)
        os.utime(outside, (0, 0))
        self.build.mkdir(parents=True)
        try:
            (self.build / "creso-link").symlink_to(outside.parent)
        except OSError as error:
            if os.name != "nt" or error.winerror != 1314:
                raise
            self.skipTest("creating links needs Developer Mode or admin rights on Windows")
        (self.build / "creso-core").mkdir()
        (self.build / "creso-core" / "link").symlink_to(outside)
        self.assertEqual(self.prune(), 0)
        self.assertTrue(outside.exists())


if __name__ == "__main__":
    unittest.main()
