#!/usr/bin/env python3
"""Guards for the GitHub workflows (token permissions, pinned runners). Run with python3 -I.

The workflows are read with a small line-based reader instead of a YAML library, so the test
needs nothing beyond the standard library. It understands the block mappings the workflows use
for `permissions:` and the runner lists in the extension release workflow.
"""

import json
import re
import unittest
from pathlib import Path


WORKFLOWS = Path(__file__).resolve().parent.parent / ".github" / "workflows"
EXTENSION_RELEASE = WORKFLOWS / "extension-release.yml"
LINUX_PACKAGES = WORKFLOWS / "linux-packages.yml"
READ_ONLY = {"read", "none"}


def indent(line):
    return len(line) - len(line.lstrip(" "))


def content_lines(text):
    """Lines without blank lines and full-line comments."""
    return [line for line in text.splitlines() if line.strip() and not line.lstrip().startswith("#")]


def mapping_at(lines, start, key_indent):
    """Parses the `permissions:` value on `lines[start]` (inline scalar or nested mapping)."""
    value = lines[start].split(":", 1)[1].strip()
    if value:
        return value
    result = {}
    for line in lines[start + 1 :]:
        if indent(line) <= key_indent:
            break
        key, _, val = line.strip().partition(":")
        result[key.strip()] = val.split("#", 1)[0].strip()
    return result


def permissions(text):
    """Returns (workflow-level permissions, {job: job-level permissions})."""
    lines = content_lines(text)
    top = None
    jobs = {}
    in_jobs = False
    job = None
    for i, line in enumerate(lines):
        level = indent(line)
        if level == 0:
            in_jobs = line.startswith("jobs:")
            if line.startswith("permissions:"):
                top = mapping_at(lines, i, 0)
        elif in_jobs and level == 2:
            job = line.strip().rstrip(":")
        elif in_jobs and level == 4 and job and line.strip().startswith("permissions:"):
            jobs[job] = mapping_at(lines, i, 4)
    return top, jobs


def grants_write(perms):
    if isinstance(perms, str):
        return perms not in {"read-all", "{}"}
    return any(value not in READ_ONLY for value in perms.values())


def extension_runner_lists(text):
    """Every `runners='[...]'` list the extension release workflow can select."""
    return [json.loads(match) for match in re.findall(r"runners='(\[[^']*\])'", text)]


def linux_package_runners(text):
    return set(re.findall(r"^\s*runner:\s*(\S+)\s*$", text, flags=re.MULTILINE))


class PermissionTests(unittest.TestCase):
    def test_every_workflow_defaults_to_a_read_only_token(self):
        for path in sorted(WORKFLOWS.glob("*.yml")):
            with self.subTest(workflow=path.name):
                top, _ = permissions(path.read_text())
                self.assertIsNotNone(top, "declare a workflow-level `permissions:` block")
                self.assertFalse(grants_write(top), f"workflow-level permissions grant write: {top}")

    def test_only_the_extension_publish_job_can_write(self):
        top, jobs = permissions(EXTENSION_RELEASE.read_text())
        self.assertEqual(top, {"contents": "read"})
        writers = sorted(job for job, perms in jobs.items() if grants_write(perms))
        self.assertEqual(writers, ["publish"])
        self.assertEqual(jobs["publish"], {"contents": "write"})

    def test_reader_sees_job_level_write_access(self):
        top, jobs = permissions(
            "permissions:\n  contents: read\n\njobs:\n  build:\n    runs-on: x\n"
            "    # permissions: ignored comment\n    permissions: write-all\n"
            "  publish:\n    permissions:\n      contents: write  # releases\n"
            "      id-token: none\n    steps: []\n"
        )
        self.assertEqual(top, {"contents": "read"})
        self.assertEqual(jobs, {"build": "write-all", "publish": {"contents": "write", "id-token": "none"}})
        self.assertTrue(grants_write(jobs["build"]))
        self.assertTrue(grants_write(jobs["publish"]))
        self.assertFalse(grants_write({"contents": "read", "pull-requests": "none"}))


class RunnerTests(unittest.TestCase):
    def test_extension_runners_are_pinned(self):
        lists = extension_runner_lists(EXTENSION_RELEASE.read_text())
        self.assertGreaterEqual(len(lists), 3, "runner lists not found")
        for runners in lists:
            for runner in runners:
                self.assertNotRegex(runner, r"-latest$", f"pin {runner} to an OS version")

    def test_linux_extensions_build_where_the_app_packages_build(self):
        # The app packages require glibc 2.39 (Ubuntu 24.04); extensions built on a newer
        # runner would need a newer glibc than the app and fail to start there.
        app = linux_package_runners(LINUX_PACKAGES.read_text())
        self.assertEqual(app, {"ubuntu-24.04", "ubuntu-24.04-arm"})
        linux_lists = [
            {runner for runner in runners if runner.startswith("ubuntu")}
            for runners in extension_runner_lists(EXTENSION_RELEASE.read_text())
        ]
        linux_lists = [runners for runners in linux_lists if runners]
        self.assertGreaterEqual(len(linux_lists), 2, "all and linux runner lists not found")
        for runners in linux_lists:
            self.assertEqual(runners, app)


if __name__ == "__main__":
    unittest.main()
