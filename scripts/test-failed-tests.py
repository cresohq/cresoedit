#!/usr/bin/env python3
"""Tests for the command that repeats failed tests. Run with python3 -I."""

import importlib.util
import shlex
import unittest
from pathlib import Path

spec = importlib.util.spec_from_file_location("failed_tests", Path(__file__).with_name("failed-tests.py"))
failed = importlib.util.module_from_spec(spec)
spec.loader.exec_module(failed)

REPORT = """<?xml version="1.0" encoding="UTF-8"?>
<testsuites name="nextest-run" tests="4" failures="1" errors="1">
  <testsuite name="creso-git" tests="2"><testcase name="parser::tests::reads"/>
    <testcase name="blame::tests::maps"><failure type="test failure">left != right</failure></testcase></testsuite>
  <testsuite name="creso-cli::programs" tests="2"><testcase name="starts"/>
    <testcase name="ends"><error type="abort"/></testcase></testsuite>
</testsuites>"""


class FailedTests(unittest.TestCase):
    def test_finds_failures_and_errors_only(self):
        self.assertEqual(
            failed.failed_tests(REPORT), [("creso-git", "blame::tests::maps"), ("creso-cli::programs", "ends")]
        )

    def test_the_command_names_each_test_in_its_program(self):
        command = shlex.split(failed.rerun_command(failed.failed_tests(REPORT), ["-p", "creso-git"]))
        self.assertEqual(command[:7], ["cargo", "nextest", "run", "--locked", "-p", "creso-git", "--no-fail-fast"])
        self.assertEqual(
            command[-1],
            "(binary_id(=creso-git) & test(=blame::tests::maps)) | (binary_id(=creso-cli::programs) & test(=ends))",
        )

    def test_no_command_without_failures_or_with_too_many(self):
        self.assertIsNone(failed.rerun_command([], []))
        self.assertIsNone(failed.rerun_command([("a", "b")] * (failed.MOST_TESTS + 1), []))


if __name__ == "__main__":
    unittest.main()
