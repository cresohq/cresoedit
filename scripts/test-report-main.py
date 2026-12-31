#!/usr/bin/env python3
"""Tests for the issue about a red `main`. Run with python3 -I."""

import importlib.util
import unittest
from pathlib import Path

spec = importlib.util.spec_from_file_location("report_main", Path(__file__).with_name("report-main.py"))
report = importlib.util.module_from_spec(spec)
spec.loader.exec_module(report)


def after(state, results, number=10, newer=()):
    return report.next_state(state, results, number, lambda job: job in newer)


class StateTests(unittest.TestCase):
    def test_a_failed_job_stays_until_it_passes(self):
        cases = [
            ("first failure", {}, {"linux": "failure", "lint": "success"}, {"linux": 10}),
            ("a second job", {"linux": 9}, {"linux": "failure", "test": "failure"}, {"linux": 10, "test": 10}),
            ("passes again", {"linux": 9}, {"linux": "success"}, {}),
            ("a run without the job", {"windows": 9}, {"linux": "success", "windows": "skipped"}, {"windows": 9}),
            ("a cancelled job", {"test": 9}, {"test": "cancelled"}, {"test": 9}),
            ("the same run started again", {"linux": 10}, {"linux": "success"}, {}),
        ]
        for name, state, results, expected in cases:
            with self.subTest(name):
                self.assertEqual(after(state, results), expected)

    def test_an_older_run_that_ends_late_changes_nothing(self):
        self.assertEqual(after({"linux": 12}, {"linux": "success"}), {"linux": 12})
        self.assertEqual(after({}, {"linux": "failure"}, newer=["linux"]), {})

    def test_the_text_keeps_the_state_and_the_details(self):
        details = {"linux": ["- **linux** since at least abc: [log](x)", "  - `creso-git a::b`"]}
        text = report.body({"linux": 10, "test": 11}, details)
        self.assertEqual(report.read_state(text), {"linux": 10, "test": 11})
        self.assertEqual(report.old_details(text), {**details, "test": ["- **test**"]})
        self.assertEqual(report.read_state("written by a person"), {})


class LogTests(unittest.TestCase):
    def test_finds_failed_tests_and_scenarios_once(self):
        log = "\n".join([
            "2026-12-30T09:14:01.1Z \x1b[31;1m        FAIL\x1b[0m [  22.665s] (2875/9940) creso-cli::programs an_update",
            "2026-12-30T09:14:02.1Z         FAIL [  22.665s] creso-cli::programs an_update",
            "2026-12-30T09:14:02.1Z         PASS [   0.665s] creso-cli::programs other",
            "2026-12-30T09:14:03.1Z test perf_harness::scenarios::typing ... FAILED",
            "2026-12-30T09:14:03.1Z test perf_harness::scenarios::moving ... ok",
        ])
        self.assertEqual(report.failed_tests(log), ["creso-cli::programs an_update", "perf_harness::scenarios::typing"])


if __name__ == "__main__":
    unittest.main()
