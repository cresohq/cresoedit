#!/usr/bin/env python3
"""Tests for the branch selection of prune-merged-branches.py. Run with python3 -I."""

from pathlib import Path
import runpy
import unittest

prune = runpy.run_path(str(Path(__file__).resolve().with_name("prune-merged-branches.py")))
Branch = prune["Branch"]
select = prune["select"]
issue_number = prune["issue_number"]


def run(branches, merged=None, open_heads=(), working=(), worktrees=(), base=()):
    delete, keep = select(branches, merged or {}, set(open_heads), set(working), set(worktrees),
                          lambda tip: tip in base)
    return [b.name for b in delete], {b.name: reason for b, reason in keep}


class SelectTests(unittest.TestCase):
    def test_squash_merged_branch_is_deleted_by_its_pull_request_head(self):
        delete, _ = run([Branch("pilot/12-x", "a1", True)], merged={"pilot/12-x": {"a1"}})
        self.assertEqual(delete, ["pilot/12-x"])

    def test_commits_after_the_merged_head_keep_the_branch(self):
        delete, keep = run([Branch("pilot/12-x", "b2", True)], merged={"pilot/12-x": {"a1"}})
        self.assertEqual(delete, [])
        self.assertEqual(keep, {"pilot/12-x": "not merged"})

    def test_branch_in_main_is_deleted_without_a_pull_request(self):
        delete, _ = run([Branch("fix", "c3", False)], base={"c3"})
        self.assertEqual(delete, ["fix"])

    def test_skips(self):
        branches = [
            Branch("main", "m", True),
            Branch("main", "m", False),
            Branch("sparkle-feed", "s", True),
            Branch("feature", "f", True),
            Branch("agent/461-release-guards", "g", True),
            Branch("old", "o", False),
        ]
        delete, keep = run(
            branches,
            merged={name: {tip} for name, tip in (("feature", "f"), ("old", "o"),
                                                  ("agent/461-release-guards", "g"))},
            open_heads={"feature"},
            working={461},
            worktrees={"old"},
            base={"m", "s"},
        )
        self.assertEqual(delete, [])
        self.assertEqual(keep, {
            "main": "protected",
            "sparkle-feed": "protected",
            "feature": "open pull request",
            "agent/461-release-guards": "issue is agent:working",
            "old": "checked out in a worktree",
        })

    def test_issue_number(self):
        self.assertEqual(issue_number("pilot/7"), 7)
        self.assertEqual(issue_number("agent/461-release-guards"), 461)
        self.assertEqual(issue_number("pilot/7-fix-2"), 7)
        self.assertIsNone(issue_number("feature/fix-2x"))
        self.assertIsNone(issue_number("sparkle-feed"))


if __name__ == "__main__":
    unittest.main()
