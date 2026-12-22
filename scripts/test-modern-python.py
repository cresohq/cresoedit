#!/usr/bin/env python3
"""Tests for modern-python.sh. Run with python3 -I."""

import os
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).resolve().parent / "modern-python.sh"


@unittest.skipIf(os.name == "nt", "windows-python.sh picks the Python on Windows")
class ModernPythonTest(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name).resolve()
        (self.root / "scripts").mkdir()
        self.script = self.root / "scripts" / SCRIPT.name
        shutil.copy(SCRIPT, self.script)

    def tool(self, folder, name, body):
        path = self.root / folder / name
        path.parent.mkdir(exist_ok=True)
        path.write_text(f"#!/bin/sh\n{body}\n")
        path.chmod(0o755)
        return path.parent

    def run_script(self, *dirs):
        path = ":".join([*map(str, dirs), "/usr/bin", "/bin"])
        command = (
            f'set -euo pipefail; . "{self.script}"; '
            'python3 -I -c "import tomllib; print(1)"; command -v python3; command -v marker'
        )
        return subprocess.run(
            ["/bin/bash", "-c", command],
            env={"PATH": path, "HOME": str(self.root)},
            capture_output=True,
            text=True,
            check=False,
        )

    def test_a_modern_python_is_left_alone(self):
        new = self.tool("new", "python3", f'exec "{sys.executable}" "$@"')
        self.tool("new", "marker", "")
        result = self.run_script(new)
        self.assertEqual(result.stdout.split(), ["1", f"{new}/python3", f"{new}/marker"])
        self.assertFalse((self.root / "target").exists())

    def test_an_old_python_is_replaced_without_reordering_other_tools(self):
        old = self.tool("old", "python3", "exit 1")
        self.tool("old", "marker", "")
        new = self.tool("new", "python3.12", f'exec "{sys.executable}" "$@"')
        self.tool("new", "marker", "")
        result = self.run_script(old, new)
        shim = self.root / "target" / "modern-python" / "python3"
        self.assertEqual(result.stdout.split(), ["1", str(shim), f"{old}/marker"], result.stderr)
        self.assertEqual(os.listdir(shim.parent), ["python3"])


if __name__ == "__main__":
    unittest.main()
