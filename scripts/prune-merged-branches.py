#!/usr/bin/env python3
"""List (or delete with --delete) branches whose work is already in main.

A branch counts as merged when its tip is in `origin/main` (merge or fast-forward) or when its tip
is the head of a merged pull request (squash merge). It is kept when it is `main` or another
protected branch, has an open pull request, belongs to an issue labeled `agent:working`, or is
checked out in a worktree. Run from the repository root with `gh` signed in; dry run by default.
"""

import argparse
from dataclasses import dataclass
import json
import re
import subprocess
import sys

REMOTE = "origin"
BASE = "main"
PROTECTED = {BASE, "HEAD", "sparkle-feed"}


@dataclass(frozen=True)
class Branch:
    name: str  # without the `origin/` prefix
    tip: str
    remote: bool


def issue_number(name):
    """The issue a branch like `agent/461-slug` or `pilot/7` belongs to."""
    match = re.search(r"(?:^|/)(\d+)(?:-[^/]*)?$", name)
    return int(match.group(1)) if match else None


def keep_reason(branch, open_heads, working_issues, worktree_branches):
    if branch.name in PROTECTED:
        return "protected"
    if branch.name in open_heads:
        return "open pull request"
    if issue_number(branch.name) in working_issues:
        return "issue is agent:working"
    if branch.name in worktree_branches:
        return "checked out in a worktree"
    return None


def select(branches, merged_heads, open_heads, working_issues, worktree_branches, in_base):
    """Splits branches into ([merged branches to delete], [(branch, reason it stays)]).

    `merged_heads` maps a branch name to the head commits of its merged pull requests;
    `in_base(tip)` tells whether a commit is already part of the base branch.
    """
    delete, keep = [], []
    for branch in branches:
        reason = keep_reason(branch, open_heads, working_issues, worktree_branches)
        if reason is None:
            if branch.tip in merged_heads.get(branch.name, ()) or in_base(branch.tip):
                delete.append(branch)
                continue
            reason = "not merged"
        keep.append((branch, reason))
    return delete, keep


def git(*args, check=True):
    return subprocess.run(["git", *args], check=check, text=True, capture_output=True)


def gh_json(*args):
    return json.loads(subprocess.check_output(["gh", *args], text=True))


def list_branches():
    lines = git("for-each-ref", "--format=%(refname)%09%(objectname)",
                f"refs/remotes/{REMOTE}/", "refs/heads/").stdout.splitlines()
    branches = []
    for line in lines:
        ref, tip = line.split("\t")
        remote_prefix = f"refs/remotes/{REMOTE}/"
        if ref.startswith(remote_prefix):
            branches.append(Branch(ref.removeprefix(remote_prefix), tip, True))
        else:
            branches.append(Branch(ref.removeprefix("refs/heads/"), tip, False))
    return branches


def worktree_branches():
    out = git("worktree", "list", "--porcelain").stdout
    return {line.removeprefix("branch refs/heads/") for line in out.splitlines()
            if line.startswith("branch refs/heads/")}


def pull_requests():
    prs = gh_json("pr", "list", "--state", "all", "--limit", "1000",
                  "--json", "headRefName,headRefOid,state")
    merged, open_heads = {}, set()
    for pr in prs:
        if pr["state"] == "MERGED":
            merged.setdefault(pr["headRefName"], set()).add(pr["headRefOid"])
        elif pr["state"] == "OPEN":
            open_heads.add(pr["headRefName"])
    return merged, open_heads


def working_issues():
    issues = gh_json("issue", "list", "--label", "agent:working", "--state", "open",
                     "--limit", "200", "--json", "number")
    return {issue["number"] for issue in issues}


def in_base(tip):
    return git("merge-base", "--is-ancestor", tip, f"{REMOTE}/{BASE}", check=False).returncode == 0


def label(branch):
    return f"{REMOTE}/{branch.name}" if branch.remote else branch.name


def delete_branches(branches):
    remote = [branch.name for branch in branches if branch.remote]
    local = [branch.name for branch in branches if not branch.remote]
    if remote:
        git("push", REMOTE, "--delete", *remote)
    if local:
        git("branch", "-D", *local)


def main():
    parser = argparse.ArgumentParser(description=__doc__,
                                     formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--delete", action="store_true", help="delete the listed branches")
    parser.add_argument("--verbose", action="store_true", help="also list kept branches")
    args = parser.parse_args()
    git("fetch", "--prune", "--quiet", REMOTE)
    merged, open_heads = pull_requests()
    delete, keep = select(list_branches(), merged, open_heads, working_issues(),
                          worktree_branches(), in_base)
    for branch in delete:
        print(f"{'delete' if args.delete else 'would delete'} {label(branch)}")
    if args.verbose:
        for branch, reason in keep:
            print(f"keep {label(branch)} ({reason})")
    if not delete:
        print("No merged branches.")
    elif args.delete:
        delete_branches(delete)
    else:
        print("Dry run: pass --delete to delete them.")
    return 0


if __name__ == "__main__":
    try:
        sys.exit(main())
    except subprocess.CalledProcessError as error:
        print(f"{' '.join(error.cmd)} failed: {(error.stderr or '').strip()}", file=sys.stderr)
        sys.exit(1)
