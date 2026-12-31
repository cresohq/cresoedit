#!/usr/bin/env python3
"""Keeps one GitHub issue open while a job of CI fails on `main`. Run with python3 -I.

The `report` job of ci.yml calls it after every run on `main`, with the results of the other jobs in
NEEDS. The first failure opens the issue, later runs update it, and it is closed once every job that
failed has passed again. Not every run has every job (Windows runs at night only), so the issue
remembers in a comment of its text which jobs failed, and in which run. Runs can end in another order
than they started: a result only counts when no newer run has one for the same job.
"""

import json
import os
import re
import subprocess
import sys

LABEL = "main-red"
MOST_TESTS = 20
STATE = re.compile(r"<!-- failed: (\{.*?\}) -->")
ESCAPES = re.compile(r"\x1b\[[0-9;]*m")
FAILED_TEST = re.compile(r"^\S+ +FAIL \[ *[\d.]+s\] (?:\([^)]*\) )?(.+)$")
FAILED_SCENARIO = re.compile(r"^\S+ test (perf_harness::\S+) \.\.\. FAILED$")


def gh(*arguments, text=None):
    done = subprocess.run(["gh", *arguments], input=text, text=True, encoding="utf-8", capture_output=True)
    if done.returncode != 0:
        raise SystemExit(f"gh {' '.join(arguments[:3])} failed: {done.stderr.strip()}")
    return done.stdout


def read_state(body):
    """The jobs that failed, each with the number of the run, as the issue has them."""
    found = STATE.search(body or "")
    return json.loads(found.group(1)) if found else {}


def next_state(state, results, number, newer_passed):
    """`state` after run `number` with `results` (job: result). `newer_passed` says whether a newer run
    passed a job. A job that was skipped or cancelled says nothing."""
    state = dict(state)
    for job, result in results.items():
        if state.get(job, 0) > number:
            continue
        if result == "success":
            state.pop(job, None)
        elif result == "failure" and not newer_passed(job):
            state[job] = number
    return state


def failed_tests(log):
    """The names of the failed tests in the log of a job, each once."""
    found = []
    for line in ESCAPES.sub("", log).splitlines():
        match = FAILED_TEST.match(line) or FAILED_SCENARIO.match(line)
        if match and match.group(1) not in found:
            found.append(match.group(1))
    return found


def title(state):
    return f"CI is red on main: {', '.join(sorted(state))}"


def body(state, details):
    lines = ["These jobs fail on `main`. The issue closes by itself once they pass again.", ""]
    for job in sorted(state):
        lines += details.get(job, [f"- **{job}**"])
    lines += [
        "",
        "Find the cause and fix it, in the code or in the test. A test that fails only sometimes has a cause as "
        "well: do not just start the run again.",
        "",
        f"<!-- failed: {json.dumps(state, sort_keys=True)} -->",
    ]
    return "\n".join(lines)


def old_details(text):
    """The lines about each job in the text of the issue."""
    details, job = {}, None
    for line in (text or "").splitlines():
        if match := re.match(r"- \*\*([\w-]+)\*\*", line):
            job = match.group(1)
            details[job] = [line]
        elif job and line.startswith("  - "):
            details[job].append(line)
        else:
            job = None
    return details


class Repository:
    def __init__(self, name):
        self.name = name

    def jobs(self, run):
        text = gh("api", f"repos/{self.name}/actions/runs/{run}/jobs?per_page=100")
        # The jobs of a called workflow are named "caller / job".
        return [{**job, "name": job["name"].split(" / ")[0]} for job in json.loads(text)["jobs"]]

    def newer_passed(self, number):
        """Whether a run on `main` after run `number` passed a job; asks GitHub at most once."""
        passed = None

        def answer(job):
            nonlocal passed
            if passed is None:
                runs = json.loads(gh("api", f"repos/{self.name}/actions/workflows/ci.yml/runs?branch=main&per_page=20"))
                newer = [run["id"] for run in runs["workflow_runs"]
                         if run["run_number"] > number and run["event"] != "pull_request"]
                passed = {entry["name"] for run in newer for entry in self.jobs(run)
                          if entry["conclusion"] == "success"}
            return job in passed

        return answer

    def issue(self):
        text = gh("issue", "list", "-R", self.name, "--label", LABEL, "--state", "open", "--json", "number,body")
        return next(iter(json.loads(text)), None)

    def describe(self, job, run, commit):
        entries = [entry for entry in self.jobs(run) if entry["name"] == job and entry["conclusion"] == "failure"]
        link = entries[0]["html_url"] if entries else f"https://github.com/{self.name}/actions/runs/{run}"
        lines = [f"- **{job}** since at least {commit}: [log]({link})"]
        tests = []
        for entry in entries:
            log = subprocess.run(
                ["gh", "api", "--allow-escape-sequences", f"repos/{self.name}/actions/jobs/{entry['id']}/logs"],
                capture_output=True,
            )
            if log.returncode == 0:
                tests += failed_tests(log.stdout.decode("utf-8", "replace"))
            else:
                print(f"::warning::No log of {job}: {log.stderr.decode('utf-8', 'replace').strip()}")
        lines += [f"  - `{test}`" for test in tests[:MOST_TESTS]]
        if len(tests) > MOST_TESTS:
            lines.append(f"  - and {len(tests) - MOST_TESTS} more")
        return lines


def main():
    repository = Repository(os.environ["GITHUB_REPOSITORY"])
    run, number = os.environ["GITHUB_RUN_ID"], int(os.environ["GITHUB_RUN_NUMBER"])
    results = {job: entry["result"] for job, entry in json.loads(os.environ["NEEDS"]).items()}
    issue = repository.issue()
    old = read_state(issue["body"]) if issue else {}
    new = next_state(old, results, number, repository.newer_passed(number))
    link = f"https://github.com/{repository.name}/actions/runs/{run}"
    if new == old:
        print(f"Nothing new: {', '.join(sorted(new)) or 'main is green'}.")
    elif not new:
        gh("issue", "close", str(issue["number"]), "-R", repository.name, "--comment", f"Green again: {link}")
        print(f"Closed #{issue['number']}.")
    else:
        details = old_details(issue["body"]) if issue else {}
        commit = os.environ["GITHUB_SHA"][:8]
        for job in new:
            # The first commit that failed says more than the last one.
            if job not in old:
                details[job] = repository.describe(job, run, commit)
        text = body(new, details)
        if issue:
            gh("issue", "edit", str(issue["number"]), "-R", repository.name, "--title", title(new), "--body-file", "-", text=text)
            print(f"Updated #{issue['number']}.")
        else:
            gh("label", "create", LABEL, "-R", repository.name, "--force", "--color", "B60205",
               "--description", "CI fails on main; opened and closed by CI")
            print(gh("issue", "create", "-R", repository.name, "--label", LABEL, "--title", title(new), "--body-file", "-", text=text))


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8")
    main()
