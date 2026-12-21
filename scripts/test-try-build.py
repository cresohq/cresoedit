#!/usr/bin/env python3
"""Tests for scripts/try-build.sh. Run with python3 -I.

The script runs with stub `uname`, `cargo`, and `git` commands first on PATH, so no real build
starts and the operating system can be faked.
"""

import os
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path


# By full path: Windows looks in System32 before PATH and would start WSL's bash.exe there.
BASH = shutil.which("bash") or "bash"
SCRIPT = Path(__file__).resolve().parent / "try-build.sh"


def write_stub(folder, name, body):
    path = folder / name
    path.write_text(f"#!/bin/sh\n{body}\n", encoding="utf-8", newline="\n")
    path.chmod(0o755)


class TryBuildTests(unittest.TestCase):
    def run_script(self, system):
        with tempfile.TemporaryDirectory() as tmp:
            tmp = Path(tmp)
            stubs = tmp / "bin"
            stubs.mkdir()
            calls = tmp / "calls"
            write_stub(stubs, "uname", f"echo {system}")
            write_stub(stubs, "cargo", f'echo cargo "$@" >> "{calls.as_posix()}"\nexit 42')
            write_stub(stubs, "cmake", "exit 0")
            write_stub(stubs, "git", "echo fixture")
            env = dict(os.environ)
            env["PATH"] = f"{stubs}{os.pathsep}{env.get('PATH', '')}"
            env["CARGO_TARGET_DIR"] = str(tmp / "target")
            result = subprocess.run(
                [
                    BASH, "-c",
                    'cd "$1" || exit 98; export PATH="$PWD:$PATH"; '
                    '[[ "$(command -v cargo)" == "$PWD/cargo" ]] || exit 99; '
                    'exec bash "$2" --no-pull',
                    "fixture", stubs.as_posix(), SCRIPT.as_posix(),
                ],
                env=env,
                capture_output=True,
                text=True,
                timeout=60,
                check=False,
            )
            called = calls.read_text(encoding="utf-8") if calls.exists() else ""
            return result, called

    def test_syntax_is_valid(self):
        result = subprocess.run([BASH, "-n", str(SCRIPT)], capture_output=True, text=True, check=False)
        self.assertEqual(result.returncode, 0, result.stderr)

    def test_macos_stops_before_building(self):
        result, called = self.run_script("Darwin")
        self.assertEqual(result.returncode, 1)
        self.assertEqual(called, "")
        self.assertIn("bundle-macos.sh", result.stderr)
        self.assertIn("CRESO_BUNDLE_DIR", result.stderr)
        self.assertNotIn("Started", result.stdout)

    def test_linux_reaches_the_build(self):
        result, called = self.run_script("Linux")
        self.assertEqual(result.returncode, 42, result.stderr)
        self.assertIn("cargo build", called)
        self.assertNotIn("Started", result.stdout)


if __name__ == "__main__":
    unittest.main()
