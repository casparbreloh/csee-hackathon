import json
import os
import stat
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

FACTORY = Path(__file__).with_name("factory.py")
PATHS = Path(__file__).with_name("review-paths.txt")

FAKE_GH = r'''#!/usr/bin/env python3
import json, os, sys
state_path, log_path = os.environ["FAKE_GH_STATE"], os.environ["FAKE_GH_LOG"]
state = json.load(open(state_path))
args = sys.argv[1:]
with open(log_path, "a") as log:
    log.write(json.dumps(args) + "\n")

def save():
    json.dump(state, open(state_path, "w"))

def path():
    return next(a for a in args[1:] if a.startswith("repos/"))

out = ""
if args[:2] == ["pr", "list"]:
    out = json.dumps(state["open"])
elif args[:2] == ["pr", "view"]:
    out = json.dumps(state["prs"][args[2]])
elif args[:2] == ["pr", "merge"]:
    if args[2] in state.get("merge_fails", []):
        sys.stderr.write("GraphQL: Pull request is not mergeable\n")
        sys.exit(1)
    state["merged"].append(args[2])
    save()
elif args[0] == "api":
    p = path()
    if p.endswith("/commits/main"):
        if len(state["main"]) > 1:
            state["main"].pop(0)
            save()
        out = json.dumps({"sha": state["main"][0]})
    elif "/actions/workflows/ci.yml/runs" in p:
        sha = p.split("head_sha=")[1].split("&")[0]
        out = json.dumps({"workflow_runs": state["ci"].get(sha, [])})
    elif "/compare/" in p:
        sha = p.split("...")[1]
        out = json.dumps({"behind_by": state["behind"].get(sha, 0), "base_commit": {"sha": state["main"][0]}})
    elif "/pulls/" in p and p.endswith("/files"):
        number = p.split("/pulls/")[1].split("/")[0]
        out = "\n".join(json.dumps(f) for f in state["files"][number])
print(out)
'''


def pr_state(**overrides):
    base = {
        "state": "OPEN",
        "isDraft": False,
        "baseRefName": "main",
        "headRefOid": "abc123",
        "author": {"login": "agent-owner"},
        "labels": [],
        "reviews": [],
        "changedFiles": 2,
    }
    base.update(overrides)
    return base


def state(**overrides):
    base = {
        "pr": pr_state(),
        "ci": {"status": "completed", "conclusion": "success"},
        "behind_by": 0,
        "files": [
            {"filename": "crates/desktop/src/macos/suggestion.rs", "status": "modified", "additions": 4, "deletions": 2},
            {"filename": "crates/agent/tests/new_case.rs", "status": "added", "additions": 12, "deletions": 0},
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


def review(login, verdict, oid="abc123"):
    return {"author": {"login": login}, "state": verdict, "commit": {"oid": oid}}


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
        for path in (
            ".github/workflows/ci.yml",
            "lint/rules/no-comments.yml",
            "lint/scan",
            "crates/agent/Cargo.toml",
            "Cargo.lock",
            ".cargo/config.toml",
            "crates/agent/.cargo/config.toml",
            "clippy.toml",
            "crates/observation/build.rs",
            "crates/agent/src/.gitignore",
            "crates/agent/src/.ignore",
            "crates/observation/inspector/package.json",
            "crates/observation/src/capture/infra/macos.swift",
            "crates/desktop/src/macos/finder.rs",
            "crates/desktop/src/macos/numbers.applescript",
            "AGENTS.md",
        ):
            files = [{"filename": path, "status": "added", "additions": 1, "deletions": 0}]
            decision = decide(state(files=files, changedFiles=1))
            self.assertEqual(decision["tier"], "human", path)
            self.assertEqual(decision["action"], "review", path)
            self.assertIn(path, " ".join(decision["reasons"]))

    def test_moving_a_file_out_of_a_review_path_still_needs_a_human(self):
        files = [{"filename": "crates/agent/src/moved.rs", "previous_filename": "crates/agent/src/decision.rs", "status": "renamed", "additions": 0, "deletions": 0}]
        self.assertEqual(decide(state(files=files, changedFiles=1))["tier"], "human")

    def test_new_test_files_merge_but_any_change_to_an_existing_test_needs_a_human(self):
        added = [{"filename": "crates/agent/tests/another_case.rs", "status": "added", "additions": 30, "deletions": 0}]
        self.assertEqual(decide(state(files=added, changedFiles=1))["tier"], "auto")
        for change in (
            {"filename": "crates/agent/tests/plans.rs", "status": "modified", "additions": 1, "deletions": 0},
            {"filename": "crates/agent/tests/plans.rs", "status": "modified", "additions": 1, "deletions": 1},
            {"filename": "crates/agent/tests/plans.rs", "status": "removed", "additions": 0, "deletions": 40},
            {"filename": "crates/agent/tests/fixtures/purchase.json", "status": "modified", "additions": 2, "deletions": 2},
        ):
            decision = decide(state(files=[change], changedFiles=1))
            self.assertEqual(decision["tier"], "human", change)
            self.assertIn("existing test", " ".join(decision["reasons"]))

    def test_a_truncated_file_list_needs_a_human(self):
        decision = decide(state(changedFiles=3500))
        self.assertEqual(decision["tier"], "human")
        self.assertIn("3500", " ".join(decision["reasons"]))

    def test_only_each_reviewers_latest_review_on_the_head_commit_counts(self):
        files = [{"filename": "crates/agent/src/decision.rs", "status": "modified", "additions": 3, "deletions": 1}]
        cases = {
            "self": ([review("agent-owner", "APPROVED")], "review"),
            "stale": ([review("teammate", "APPROVED", "old999")], "review"),
            "then changes requested": ([review("teammate", "APPROVED"), review("teammate", "CHANGES_REQUESTED")], "review"),
            "other reviewer objects": ([review("teammate", "APPROVED"), review("lead", "CHANGES_REQUESTED")], "review"),
            "comment after approval": ([review("teammate", "APPROVED"), review("teammate", "COMMENTED")], "merge"),
            "approved": ([review("teammate", "APPROVED")], "merge"),
        }
        for name, (reviews, action) in cases.items():
            decision = decide(state(files=files, changedFiles=1, reviews=reviews))
            self.assertEqual(decision["action"], action, name)


class Sweep(unittest.TestCase):
    def run_sweep(self, scenario):
        folder = Path(tempfile.mkdtemp())
        gh = folder / "gh"
        gh.write_text(FAKE_GH)
        gh.chmod(gh.stat().st_mode | stat.S_IEXEC)
        (folder / "state.json").write_text(json.dumps(scenario))
        env = dict(os.environ, PATH=f"{folder}:{os.environ['PATH']}", GH_REPO="owner/repo",
                   FAKE_GH_STATE=str(folder / "state.json"), FAKE_GH_LOG=str(folder / "log"))
        result = subprocess.run([sys.executable, str(FACTORY), "sweep"], capture_output=True, text=True, env=env)
        calls = [json.loads(line) for line in (folder / "log").read_text().splitlines()]
        final = json.loads((folder / "state.json").read_text())
        return result, calls, final

    def scenario(self, **overrides):
        base = {
            "open": [{"number": 40, "isCrossRepository": False}],
            "prs": {"40": pr_state(headRefOid="h40", changedFiles=1)},
            "ci": {"h40": [{"status": "completed", "conclusion": "success"}]},
            "behind": {},
            "files": {"40": [{"filename": "crates/desktop/src/macos/suggestion.rs", "status": "modified", "additions": 3, "deletions": 1}]},
            "main": ["m1"],
            "merged": [],
        }
        base.update(overrides)
        return base

    def comments(self, calls, number):
        return [c[c.index("--body") + 1] for c in calls if c[:3] == ["pr", "comment", number]]

    def test_merges_then_reports_and_starts_ci_on_main(self):
        result, calls, final = self.run_sweep(self.scenario())
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(final["merged"], ["40"])
        merge = next(c for c in calls if c[:2] == ["pr", "merge"])
        self.assertIn("h40", merge)
        self.assertLess(calls.index(merge), calls.index(next(c for c in calls if c[:2] == ["pr", "comment"])))
        self.assertIn("merged", self.comments(calls, "40")[-1])
        self.assertIn(["workflow", "run", "ci.yml", "--ref", "main"], calls)

    def test_does_not_merge_when_main_moved_after_the_check(self):
        result, calls, final = self.run_sweep(self.scenario(main=["m1", "m2"]))
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(final["merged"], [])
        self.assertIn("main moved", self.comments(calls, "40")[-1])

    def test_a_failed_merge_is_reported_and_the_sweep_continues(self):
        scenario = self.scenario(
            open=[{"number": 40, "isCrossRepository": False}, {"number": 41, "isCrossRepository": False}],
            prs={"40": pr_state(headRefOid="h40"), "41": pr_state(headRefOid="h41")},
            ci={"h40": [{"status": "completed", "conclusion": "success"}], "h41": [{"status": "completed", "conclusion": "success"}]},
            files={"40": [], "41": []},
            merge_fails=["40"],
        )
        scenario["prs"]["40"]["changedFiles"] = 0
        scenario["prs"]["41"]["changedFiles"] = 0
        result, calls, final = self.run_sweep(scenario)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("not mergeable", self.comments(calls, "40")[-1])
        self.assertEqual(final["merged"], ["41"])

    def test_fork_prs_are_never_read_or_touched(self):
        result, calls, final = self.run_sweep(self.scenario(open=[{"number": 40, "isCrossRepository": True}]))
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertFalse(any(c[:3] == ["pr", "view", "40"] for c in calls))
        self.assertEqual(final["merged"], [])

    def test_human_tier_is_labeled_and_explained_but_not_merged(self):
        files = {"40": [{"filename": "crates/agent/src/decision.rs", "status": "modified", "additions": 1, "deletions": 0}]}
        result, calls, final = self.run_sweep(self.scenario(files=files))
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(final["merged"], [])
        self.assertIn(["pr", "edit", "40", "--add-label", "factory: human", "--remove-label", "factory: auto"], calls)
        self.assertIn("decision.rs", self.comments(calls, "40")[-1])

    def test_correct_labels_are_left_alone(self):
        scenario = self.scenario(ci={})
        scenario["prs"]["40"]["labels"] = [{"name": "factory: auto"}]
        result, calls, final = self.run_sweep(scenario)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertFalse(any(c[:2] == ["pr", "edit"] for c in calls))


if __name__ == "__main__":
    unittest.main()
