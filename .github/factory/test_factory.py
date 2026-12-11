import json
import subprocess
import sys
import unittest
from pathlib import Path

FACTORY = Path(__file__).with_name("factory.py")
PATHS = Path(__file__).with_name("review-paths.txt")


def state(**overrides):
    base = {
        "pr": {
            "state": "OPEN",
            "isDraft": False,
            "baseRefName": "main",
            "headRefOid": "abc123",
            "author": {"login": "agent-owner"},
            "labels": [],
            "reviews": [],
        },
        "ci": {"status": "completed", "conclusion": "success"},
        "behind_by": 0,
        "files": [
            {"filename": "crates/desktop/src/macos/suggestion.rs", "status": "modified", "additions": 4, "deletions": 2},
            {"filename": "crates/agent/tests/plans.rs", "status": "modified", "additions": 12, "deletions": 0},
        ],
    }
    for key, value in overrides.items():
        if key in base["pr"]:
            base["pr"][key] = value
        else:
            base[key] = value
    return base


def decide(current):
    result = subprocess.run(
        [sys.executable, str(FACTORY), "decide", "--review-paths", str(PATHS)],
        input=json.dumps(current),
        capture_output=True,
        text=True,
        check=True,
    )
    return json.loads(result.stdout)


class Decide(unittest.TestCase):
    def test_green_up_to_date_low_risk_change_merges(self):
        decision = decide(state())
        self.assertEqual(decision["action"], "merge")
        self.assertEqual(decision["tier"], "auto")

    def test_waits_for_ci_and_never_merges_red(self):
        self.assertEqual(decide(state(ci={"status": "in_progress", "conclusion": None}))["action"], "wait")
        self.assertEqual(decide(state(ci=None))["action"], "wait")
        failed = decide(state(ci={"status": "completed", "conclusion": "failure"}))
        self.assertEqual(failed["action"], "blocked")
        self.assertIn("CI", " ".join(failed["reasons"]))

    def test_behind_main_must_rebase_so_the_tested_tree_is_the_merged_tree(self):
        decision = decide(state(behind_by=2))
        self.assertEqual(decision["action"], "blocked")
        self.assertIn("rebase", " ".join(decision["reasons"]))

    def test_drafts_other_bases_closed_and_held_prs_are_skipped(self):
        for overrides in ({"isDraft": True}, {"baseRefName": "feature"}, {"state": "MERGED"}, {"labels": [{"name": "hold"}]}):
            self.assertEqual(decide(state(**overrides))["action"], "skip", overrides)

    def test_review_paths_need_a_human(self):
        for path in (".github/workflows/ci.yml", "lint/rules/no-comments.yml", "crates/agent/Cargo.toml", "Cargo.lock", "crates/desktop/src/macos/finder.rs", "crates/observation/src/capture/infra/macos.swift", "AGENTS.md"):
            files = [{"filename": path, "status": "modified", "additions": 1, "deletions": 0}]
            decision = decide(state(files=files))
            self.assertEqual(decision["tier"], "human", path)
            self.assertEqual(decision["action"], "review", path)
            self.assertIn(path, " ".join(decision["reasons"]))

    def test_moving_a_file_out_of_a_review_path_still_needs_a_human(self):
        files = [{"filename": "crates/agent/src/moved.rs", "previous_filename": "crates/agent/src/decision.rs", "status": "renamed", "additions": 0, "deletions": 0}]
        self.assertEqual(decide(state(files=files))["tier"], "human")

    def test_new_tests_merge_but_edited_or_deleted_tests_need_a_human(self):
        added = [{"filename": "crates/agent/tests/new_case.rs", "status": "added", "additions": 30, "deletions": 0}]
        self.assertEqual(decide(state(files=added))["tier"], "auto")
        for change in (
            {"filename": "crates/agent/tests/plans.rs", "status": "modified", "additions": 1, "deletions": 1},
            {"filename": "crates/agent/tests/plans.rs", "status": "removed", "additions": 0, "deletions": 40},
            {"filename": "crates/agent/tests/fixtures/purchase.json", "status": "modified", "additions": 2, "deletions": 2},
        ):
            decision = decide(state(files=[change]))
            self.assertEqual(decision["tier"], "human", change)
            self.assertIn("existing test", " ".join(decision["reasons"]))

    def test_approval_from_someone_other_than_the_author_releases_a_human_tier_pr(self):
        files = [{"filename": "crates/agent/src/decision.rs", "status": "modified", "additions": 3, "deletions": 1}]
        self_approved = decide(state(files=files, reviews=[{"author": {"login": "agent-owner"}, "state": "APPROVED", "commit": {"oid": "abc123"}}]))
        self.assertEqual(self_approved["action"], "review")
        stale = decide(state(files=files, reviews=[{"author": {"login": "teammate"}, "state": "APPROVED", "commit": {"oid": "old999"}}]))
        self.assertEqual(stale["action"], "review")
        approved = decide(state(files=files, reviews=[{"author": {"login": "teammate"}, "state": "APPROVED", "commit": {"oid": "abc123"}}]))
        self.assertEqual(approved["action"], "merge")
        self.assertEqual(approved["tier"], "human")


if __name__ == "__main__":
    unittest.main()
