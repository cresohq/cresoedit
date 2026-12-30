#!/usr/bin/env python3
"""Tests for the memory benchmark on macOS. Run with python3 -I."""

import importlib.util
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

sys.dont_write_bytecode = True
spec = importlib.util.spec_from_file_location("bench_macos", Path(__file__).with_name("bench-macos.py"))
bench = importlib.util.module_from_spec(spec)
sys.modules[spec.name] = bench
spec.loader.exec_module(bench)


class ReadingTests(unittest.TestCase):
    def test_memory_is_added_up_by_kind(self):
        mib = 2**20
        sizes = {"MALLOC_SMALL": (3, 2), "MALLOC metadata": (1, 0), "IOSurface": (40, 0),
                 "IOAccelerator (graphics)": (8, 0), "IOAccelerator": (1, 0), "__TEXT": (0, 0),
                 "Owned physical footprint (unmapped) (graphics)": (107, 0),
                 "Owned physical footprint (unmapped)": (5, 0)}
        report = {"processes": [{"categories": {
            name: {"dirty": dirty * mib, "swapped": swapped * mib, "clean": 9 * mib}
            for name, (dirty, swapped) in sizes.items()}}]}
        self.assertEqual(bench.categories(report), {"heap": 4, "images": 40, "metal": 9, "driver": 107})

    def test_work_is_counted_per_key(self):
        before, after = {"instructions": 100, "cpu": 10}, {"instructions": 700, "cpu": 40}
        self.assertEqual(bench.per_unit(before, after, 10, "key"), {"key_instructions": 60, "key_cpu": 3})

    def test_the_chat_manager_of_the_editor_is_found(self):
        lines = ["  1     0 /sbin/launchd", " 20     1 /b/before", " 21    20 /b/before --chat-manager --start",
                 " 22    20 git status", " 31    30 /b/before --chat-manager --start", " 40    20"]
        self.assertEqual(bench.manager_of(20, "\n".join(lines)), [21])

    @unittest.skipUnless(sys.platform == "darwin", "macOS only")
    def test_a_process_has_memory_and_used_the_processor(self):
        import os
        usage = bench.usage([os.getpid()])
        virtual = subprocess.run(["sysctl", "-n", "kern.hv_vmm_present"], capture_output=True, text=True, check=True)
        if virtual.stdout.strip() == "1":
            # Virtual Macs, such as GitHub's, do not count instructions.
            del usage["instructions"]
        for name, value in usage.items():
            self.assertGreater(value, 0, name)


class SetupTests(unittest.TestCase):
    @unittest.skipIf(sys.platform == "win32", "makes links, which Windows only allows administrators")
    def test_only_a_scenario_with_chats_has_them(self):
        for scenario in bench.SCENARIOS:
            with self.subTest(scenario.name), tempfile.TemporaryDirectory() as folder:
                home = Path(folder) / "home"
                bench.prepare_home(home, scenario, Path(folder))
                chats = list(home.rglob("agent-chats/*.json"))
                self.assertEqual(len(chats), scenario.name in bench.WITH_CHATS)
                support = home / "Library" / "Application Support"
                # A debug build finds the same files.
                self.assertTrue((support / "cresoedit-dev" / "config.toml").samefile(support / "cresoedit" / "config.toml"))

    @unittest.skipUnless(sys.platform == "darwin" and shutil.which("clang"), "needs clang on macOS")
    def test_the_driver_compiles(self):
        with tempfile.TemporaryDirectory() as folder:
            self.assertTrue(bench.build_driver(Path(folder)).is_file())


if __name__ == "__main__":
    unittest.main()
