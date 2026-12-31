#!/usr/bin/env python3
"""Prints the command that runs only the tests that failed in the last cargo-nextest run.

`check.sh` calls it after a failure with the JUnit report that .config/nextest.toml turns on.
Usage: failed-tests.py REPORT [CARGO_PACKAGE_ARGUMENT...]
"""

import shlex
import sys
import xml.etree.ElementTree as ElementTree
from pathlib import Path

# A longer command is no help: with this many failures the cause is rarely in the single tests.
MOST_TESTS = 40


def failed_tests(report):
    """The failed tests of a JUnit report as (binary, test name), in the order of the report."""
    found = []
    for suite in ElementTree.fromstring(report).iter("testsuite"):
        for case in suite.iter("testcase"):
            if case.find("failure") is not None or case.find("error") is not None:
                found.append((suite.get("name"), case.get("name")))
    return found


def rerun_command(tests, packages):
    """The command for `tests`, or None when there are none or too many."""
    if not tests or len(tests) > MOST_TESTS:
        return None
    chosen = " | ".join(f"(binary_id(={binary}) & test(={name}))" for binary, name in tests)
    return shlex.join(["cargo", "nextest", "run", "--locked", *packages, "--no-fail-fast", "-E", chosen])


def main(arguments):
    report = Path(arguments[0])
    if not report.is_file():
        return
    tests = failed_tests(report.read_text(encoding="utf-8"))
    if command := rerun_command(tests, arguments[1:]):
        print(f"\nRun only the {len(tests)} failed test(s) again while you fix them:\n  {command}\n", file=sys.stderr)


if __name__ == "__main__":
    main(sys.argv[1:])
