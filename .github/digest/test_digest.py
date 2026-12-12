import json
import os
import stat
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

DIGEST = Path(__file__).with_name("digest.py")


def pr(title, ci="pass", gate=False, draft=False):
    return {"title": title, "ci": ci, "gate": gate, "draft": draft}


def snapshot(**overrides):
    base = {
        "main": {"sha": "m1", "ci": "success"},
        "open": {"30": pr("feat: card spacing")},
        "merged": {"28": {"title": "docs: replay notes", "by": "casparbreloh"}},
        "eval": None,
    }
    base.update(overrides)
    return base


def compare(previous, current):
    result = subprocess.run(
        [sys.executable, str(DIGEST), "compare"],
        input=json.dumps({"previous": previous, "snapshot": current}),
        capture_output=True,
        text=True,
        check=True,
    )
    return json.loads(result.stdout)


class Compare(unittest.TestCase):
    def setUp(self):
        self.quiet = compare(None, snapshot())["state"]

    def test_first_run_sets_a_baseline_and_says_so(self):
        first = compare(None, snapshot())
        self.assertTrue(first["changed"])
        self.assertFalse(first["urgent"])
        self.assertIn("1 open PR", first["text"])

    def test_nothing_new_stays_silent(self):
        again = compare(self.quiet, snapshot())
        self.assertFalse(again["changed"])
        self.assertEqual(again["text"], "")

    def test_new_merges_are_listed_once(self):
        merged = {"28": snapshot()["merged"]["28"], "31": {"title": "test: dismissal scenario", "by": "Sturm20"}}
        result = compare(self.quiet, snapshot(merged=merged))
        self.assertTrue(result["changed"])
        self.assertFalse(result["urgent"])
        self.assertIn("#31", result["text"])
        self.assertNotIn("#28", result["text"])

    def test_a_new_ready_pr_is_reported_once(self):
        waiting = snapshot(open={"30": pr("feat: card spacing"), "32": pr("fix: Finder move")})
        first = compare(self.quiet, waiting)
        self.assertIn("Ready for review: #32", first["text"])
        self.assertNotIn("#30", first["text"])
        self.assertFalse(compare(first["state"], waiting)["changed"])

    def test_a_pr_that_changes_the_checks_is_urgent(self):
        gate = snapshot(open={"30": pr("feat: card spacing"), "33": pr("ci: relax lint", gate=True)})
        result = compare(self.quiet, gate)
        self.assertTrue(result["urgent"])
        self.assertIn("#33", result["text"])

    def test_main_turning_red_is_urgent_once(self):
        red = snapshot(main={"sha": "m2", "ci": "failure"})
        first = compare(self.quiet, red)
        self.assertTrue(first["urgent"])
        self.assertIn("main", first["text"])
        self.assertFalse(compare(first["state"], red)["urgent"])

    def test_newly_failing_pr_ci_is_reported_once(self):
        failing = snapshot(open={"30": pr("feat: card spacing", ci="fail")})
        first = compare(self.quiet, failing)
        self.assertIn("CI failing", first["text"])
        self.assertFalse(compare(first["state"], failing)["changed"])

    def test_eval_regressions_are_urgent_and_improvements_are_not(self):
        good = {"model": "m", "passed": 8, "total": 8, "decision_correct": 8, "interruptions": 0, "verified": 3, "mean_latency_ms": 900.0}
        worse = dict(good, passed=7, decision_correct=7, interruptions=1)
        baseline = compare(self.quiet, snapshot(eval=good))["state"]
        regressed = compare(baseline, snapshot(eval=worse))
        self.assertTrue(regressed["urgent"])
        self.assertIn("7/8", regressed["text"])
        recovered = compare(regressed["state"], snapshot(eval=good))
        self.assertTrue(recovered["changed"])
        self.assertFalse(recovered["urgent"])

    def test_a_snapshot_without_an_eval_keeps_the_last_one(self):
        good = {"model": "m", "passed": 8, "total": 8, "decision_correct": 8, "interruptions": 0, "verified": 3, "mean_latency_ms": 900.0}
        baseline = compare(self.quiet, snapshot(eval=good))["state"]
        result = compare(baseline, snapshot(eval=None))
        self.assertFalse(result["changed"])
        self.assertEqual(result["state"]["eval"], good)

    def test_a_draft_is_reported_when_it_becomes_ready(self):
        draft = snapshot(open={"30": pr("feat: card spacing"), "34": pr("fix: Finder move", draft=True)})
        first = compare(self.quiet, draft)
        self.assertNotIn("#34", first["text"])
        ready = compare(first["state"], snapshot(open={"30": pr("feat: card spacing"), "34": pr("fix: Finder move")}))
        self.assertIn("Ready for review: #34", ready["text"])

    def test_eval_latency_noise_stays_silent(self):
        good = {"model": "m", "passed": 8, "total": 8, "errors": 0, "decision_correct": 8, "interruptions": 0, "verified": 3, "mean_latency_ms": 900.0}
        baseline = compare(self.quiet, snapshot(eval=good))["state"]
        self.assertFalse(compare(baseline, snapshot(eval=dict(good, mean_latency_ms=1400.0)))["changed"])

    def test_fewer_verified_moves_or_more_errors_are_regressions(self):
        good = {"model": "m", "passed": 8, "total": 8, "errors": 0, "decision_correct": 8, "interruptions": 0, "verified": 3, "mean_latency_ms": 900.0}
        baseline = compare(self.quiet, snapshot(eval=good))["state"]
        self.assertTrue(compare(baseline, snapshot(eval=dict(good, verified=0)))["urgent"])
        self.assertTrue(compare(baseline, snapshot(eval=dict(good, errors=2)))["urgent"])

    def test_an_eval_that_fails_to_run_is_urgent_once_and_keeps_the_last_result(self):
        good = {"model": "m", "passed": 8, "total": 8, "errors": 0, "decision_correct": 8, "interruptions": 0, "verified": 3, "mean_latency_ms": 900.0}
        baseline = compare(self.quiet, snapshot(eval=good))["state"]
        broken = snapshot(eval={"failed": "error: OPENAI_API_KEY missing"})
        first = compare(baseline, broken)
        self.assertTrue(first["urgent"])
        self.assertIn("OPENAI_API_KEY", first["text"])
        self.assertEqual(first["state"]["eval"], good)
        self.assertFalse(compare(first["state"], broken)["changed"])

    def test_any_failed_main_run_is_red(self):
        for conclusion in ("failure", "timed_out", "startup_failure"):
            result = compare(self.quiet, snapshot(main={"sha": "m2", "ci": conclusion}))
            self.assertTrue(result["urgent"], conclusion)


FAKE_GH = r'''#!/usr/bin/env python3
import json, os, sys
state = json.load(open(os.environ["FAKE_GH_STATE"]))
args = sys.argv[1:]
if args[:2] == ["run", "list"]:
    commit = args[args.index("--commit") + 1]
    print(json.dumps(state["runs"].get(commit, [])))
elif args[0] == "api" and args[1].endswith("/commits/main"):
    print(json.dumps({"sha": state["main"]}))
elif args[:2] == ["pr", "list"] and "open" in args:
    print(json.dumps(state["open"]))
elif args[:2] == ["pr", "list"] and "merged" in args:
    print(json.dumps(state["merged"]))
else:
    sys.exit(f"unexpected gh {args}")
'''


class Snapshot(unittest.TestCase):
    def setUp(self):
        self.folder = Path(tempfile.mkdtemp())
        subprocess.run(["git", "init", "-q", str(self.folder / "repo")], check=True)
        gh = self.folder / "gh"
        gh.write_text(FAKE_GH)
        gh.chmod(gh.stat().st_mode | stat.S_IEXEC)

    def watch(self, gh_state):
        (self.folder / "state.json").write_text(json.dumps(gh_state))
        env = dict(os.environ, PATH=f"{self.folder}:{os.environ['PATH']}", FAKE_GH_STATE=str(self.folder / "state.json"))
        run = subprocess.run([sys.executable, "-B", str(DIGEST.resolve()), "--json"], cwd=self.folder / "repo", env=env, capture_output=True, text=True)
        self.assertEqual(run.returncode, 0, run.stderr)
        return json.loads(run.stdout)

    def gh_state(self, **overrides):
        base = {
            "main": "m1",
            "runs": {"m1": [{"conclusion": "success", "status": "completed", "headSha": "m1"}]},
            "open": [{
                "number": 50, "title": "feat: stacked part", "baseRefName": "feat/base", "isDraft": False,
                "files": [{"path": "crates/desktop/src/macos/suggestion.rs"}], "changedFiles": 1, "statusCheckRollup": [],
            }],
            "merged": [],
        }
        base.update(overrides)
        return base

    def test_stacked_prs_and_main_ci_for_the_current_commit_are_watched(self):
        first = self.watch(self.gh_state())
        self.assertIn("1 open PR", first["text"])
        self.assertIn("main CI is success", first["text"])

    def test_main_without_a_run_for_its_commit_is_pending_not_stale(self):
        first = self.watch(self.gh_state(main="m2"))
        self.assertIn("main CI is pending", first["text"])

    def test_truncated_file_lists_and_failing_commit_statuses_are_reported(self):
        self.watch(self.gh_state(open=[]))
        big = {
            "number": 51, "title": "feat: big change", "baseRefName": "main", "isDraft": False,
            "files": [{"path": f"docs/{i}.md"} for i in range(100)], "changedFiles": 140,
            "statusCheckRollup": [{"__typename": "StatusContext", "state": "ERROR", "context": "external"}],
        }
        result = self.watch(self.gh_state(open=[big]))
        self.assertTrue(result["urgent"])
        self.assertIn("#51", result["text"])
        self.assertIn("CI failing on #51", result["text"])

    def test_merges_are_found_however_old_the_pr_is(self):
        self.watch(self.gh_state())
        merged = [{"number": 12, "title": "fix: old branch", "mergedBy": {"login": "casparbreloh"}}]
        result = self.watch(self.gh_state(merged=merged))
        self.assertIn("Merged #12 fix: old branch (by casparbreloh)", result["text"])

if __name__ == "__main__":
    unittest.main()
