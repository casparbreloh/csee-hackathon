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


def risk(files, patterns):
    reasons = []
    for change in files:
        paths = [change["filename"], change.get("previous_filename")]
        for path in filter(None, paths):
            if any(fnmatch(path, pattern) for pattern in patterns):
                reasons.append(f"touches review path `{path}`")
        edits_existing = change["status"] != "added" and (change["status"] != "modified" or change["deletions"] > 0)
        if is_test_path(change["filename"]) and edits_existing:
            reasons.append(f"changes existing test `{change['filename']}`")
    return list(dict.fromkeys(reasons))


def approved_by_someone_else(pr):
    author = pr["author"]["login"]
    head = pr["headRefOid"]
    return any(
        review["state"] == "APPROVED"
        and review["author"]["login"] != author
        and (review.get("commit") or {}).get("oid") == head
        for review in pr["reviews"]
    )


def decide(current, patterns):
    pr = current["pr"]
    reasons = risk(current["files"], patterns)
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
        return result("review", "needs approval from someone other than the author on the head commit")
    return result("merge")


def gh(*args, parse=True):
    output = subprocess.run(["gh", *args], capture_output=True, text=True, check=True).stdout
    return json.loads(output) if parse else output


def gather(number, repo):
    pr = gh("pr", "view", number, "--json", "state,isDraft,baseRefName,headRefOid,author,labels,reviews")
    sha = pr["headRefOid"]
    runs = gh("api", f"repos/{repo}/actions/workflows/ci.yml/runs?head_sha={sha}&per_page=1")["workflow_runs"]
    ci = {"status": runs[0]["status"], "conclusion": runs[0]["conclusion"]} if runs else None
    behind_by = gh("api", f"repos/{repo}/compare/{pr['baseRefName']}...{sha}")["behind_by"]
    lines = gh(
        "api", "--paginate", f"repos/{repo}/pulls/{number}/files",
        "--jq", ".[] | {filename, previous_filename, status, additions, deletions}",
        parse=False,
    )
    files = [json.loads(line) for line in lines.splitlines() if line.strip()]
    return {"pr": pr, "ci": ci, "behind_by": behind_by, "files": files}


def report(decision):
    headline = {
        "merge": "merging",
        "review": "waiting for a human review",
        "blocked": "blocked",
        "wait": "waiting for CI",
        "skip": "not eligible",
    }[decision["action"]]
    lines = [f"**Factory:** {headline} ({decision['tier']} tier)", ""]
    lines += [f"- {reason}" for reason in decision["reasons"]]
    return "\n".join(lines)


def run(number, patterns):
    repo = os.environ["GH_REPO"]
    current = gather(number, repo)
    decision = decide(current, patterns)
    for name, color in LABELS.items():
        gh("label", "create", name, "--color", color, "--force", parse=False)
    keep, drop = (AUTO, HUMAN) if decision["tier"] == "auto" else (HUMAN, AUTO)
    gh("pr", "edit", number, "--add-label", keep, "--remove-label", drop, parse=False)
    body = report(decision)
    if decision["action"] != "skip":
        gh("pr", "comment", number, "--edit-last", "--create-if-none", "--body", body, parse=False)
    summary = os.environ.get("GITHUB_STEP_SUMMARY")
    if summary:
        Path(summary).write_text(body + "\n")
    print(body)
    if decision["action"] == "merge":
        gh("pr", "merge", number, "--squash", "--match-head-commit", current["pr"]["headRefOid"], parse=False)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("command", choices=["decide", "run"])
    parser.add_argument("number", nargs="?")
    parser.add_argument("--review-paths", default=str(Path(__file__).with_name("review-paths.txt")))
    args = parser.parse_args()
    patterns = review_patterns(args.review_paths)
    if args.command == "decide":
        json.dump(decide(json.load(sys.stdin), patterns), sys.stdout)
    else:
        run(args.number, patterns)


if __name__ == "__main__":
    main()
