import argparse
import json
import os
import subprocess
import sys
from fnmatch import fnmatch
from pathlib import Path

AUTO = "factory: auto"
HUMAN = "factory: human"
HOLD = "hold"
LABELS = {AUTO: "0e8a16", HUMAN: "d93f0b", HOLD: "5319e7"}


def review_patterns(path):
    return [line.strip() for line in Path(path).read_text().splitlines() if line.strip()]


def is_test_path(path):
    return "/tests/" in f"/{path}"


def risk(pr, files, patterns):
    reasons = []
    if pr.get("changedFiles", len(files)) > len(files):
        reasons.append(f"changes {pr['changedFiles']} files but only {len(files)} could be checked")
    for change in files:
        for path in filter(None, [change["filename"], change.get("previous_filename")]):
            if any(fnmatch(path, pattern) for pattern in patterns):
                reasons.append(f"touches review path `{path}`")
            if is_test_path(path) and change["status"] != "added":
                reasons.append(f"changes existing test `{path}`")
    return list(dict.fromkeys(reasons))


def approved_by_someone_else(pr):
    latest = {}
    for review in pr["reviews"]:
        if review["state"] in ("APPROVED", "CHANGES_REQUESTED", "DISMISSED"):
            latest[review["author"]["login"]] = review
    verdicts = [review for login, review in latest.items() if login != pr["author"]["login"]]
    if any(review["state"] == "CHANGES_REQUESTED" for review in verdicts):
        return False
    return any(
        review["state"] == "APPROVED" and (review.get("commit") or {}).get("oid") == pr["headRefOid"]
        for review in verdicts
    )


def decide(current, patterns):
    pr = current["pr"]
    reasons = risk(pr, current["files"], patterns)
    tier = "human" if reasons else "auto"
    labels = {label["name"] for label in pr["labels"]}

    def result(action, *extra):
        return {"action": action, "tier": tier, "reasons": list(extra) + reasons}

    if pr["state"] != "OPEN" or pr["isDraft"] or pr["baseRefName"] != "main":
        return result("skip", "not an open, ready PR into main")
    if HOLD in labels:
        return result("skip", f"labeled `{HOLD}`")
    ci = current["ci"]
    if not ci or ci["status"] != "completed":
        return result("wait", "CI has not finished for the head commit")
    if ci["conclusion"] != "success":
        return result("blocked", f"CI {ci['conclusion']} for the head commit")
    if current["behind_by"] > 0:
        return result("blocked", f"{current['behind_by']} commits behind main; rebase so CI tests what merges")
    if tier == "human" and not approved_by_someone_else(pr):
        return result("review", "needs approval on the head commit from someone other than the author, with no changes requested")
    return result("merge")


class GhError(Exception):
    pass


def gh(*args, parse=True):
    run = subprocess.run(["gh", *args], capture_output=True, text=True)
    if run.returncode != 0:
        raise GhError(run.stderr.strip() or f"gh {' '.join(args[:2])} failed")
    return json.loads(run.stdout) if parse else run.stdout


def gather(number, repo):
    pr = gh("pr", "view", number, "--json", "state,isDraft,baseRefName,headRefOid,author,labels,reviews,changedFiles")
    sha = pr["headRefOid"]
    runs = gh("api", f"repos/{repo}/actions/workflows/ci.yml/runs?head_sha={sha}&per_page=1")["workflow_runs"]
    ci = {"status": runs[0]["status"], "conclusion": runs[0]["conclusion"]} if runs else None
    compare = gh("api", f"repos/{repo}/compare/main...{sha}")
    lines = gh(
        "api", "--paginate", f"repos/{repo}/pulls/{number}/files",
        "--jq", ".[] | {filename, previous_filename, status, additions, deletions}",
        parse=False,
    )
    files = [json.loads(line) for line in lines.splitlines() if line.strip()]
    return {"pr": pr, "ci": ci, "behind_by": compare["behind_by"], "base": compare["base_commit"]["sha"], "files": files}


HEADLINES = {
    "merged": "merged",
    "merge": "merging",
    "review": "waiting for a human review",
    "blocked": "blocked",
    "wait": "waiting",
    "skip": "not eligible",
}


def report(decision):
    lines = [f"**Factory:** {HEADLINES[decision['action']]} ({decision['tier']} tier)", ""]
    lines += [f"- {reason}" for reason in decision["reasons"]]
    return "\n".join(lines)


def label(number, pr, tier):
    keep, drop = (AUTO, HUMAN) if tier == "auto" else (HUMAN, AUTO)
    names = {entry["name"] for entry in pr["labels"]}
    if keep not in names or drop in names:
        gh("pr", "edit", number, "--add-label", keep, "--remove-label", drop, parse=False)


def merge(number, current, repo, decision):
    if gh("api", f"repos/{repo}/commits/main")["sha"] != current["base"]:
        return dict(decision, action="wait", reasons=["main moved during this run; the next run rechecks"] + decision["reasons"])
    try:
        gh("pr", "merge", number, "--squash", "--match-head-commit", current["pr"]["headRefOid"], parse=False)
    except GhError as error:
        return dict(decision, action="blocked", reasons=[f"merge failed: {error}"] + decision["reasons"])
    gh("workflow", "run", "ci.yml", "--ref", "main", parse=False)
    return dict(decision, action="merged")


def sweep(patterns):
    repo = os.environ["GH_REPO"]
    for name, color in LABELS.items():
        gh("label", "create", name, "--color", color, "--force", parse=False)
    summaries = []
    for entry in gh("pr", "list", "--state", "open", "--base", "main", "--limit", "100", "--json", "number,isCrossRepository"):
        if entry["isCrossRepository"]:
            continue
        number = str(entry["number"])
        try:
            current = gather(number, repo)
            decision = decide(current, patterns)
            label(number, current["pr"], decision["tier"])
            if decision["action"] == "merge":
                decision = merge(number, current, repo, decision)
            if decision["action"] != "skip":
                gh("pr", "comment", number, "--edit-last", "--create-if-none", "--body", report(decision), parse=False)
            summaries.append(f"#{number}: {report(decision)}")
        except GhError as error:
            summaries.append(f"#{number}: error: {error}")
    text = "\n\n".join(summaries) or "No open PRs into main."
    summary = os.environ.get("GITHUB_STEP_SUMMARY")
    if summary:
        Path(summary).write_text(text + "\n")
    print(text)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("command", choices=["decide", "sweep"])
    parser.add_argument("--review-paths", default=str(Path(__file__).with_name("review-paths.txt")))
    args = parser.parse_args()
    patterns = review_patterns(args.review_paths)
    if args.command == "decide":
        json.dump(decide(json.load(sys.stdin), patterns), sys.stdout)
    else:
        sweep(patterns)


if __name__ == "__main__":
    main()
