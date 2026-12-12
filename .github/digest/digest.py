import argparse
import json
import subprocess
import sys
from fnmatch import fnmatch
from pathlib import Path

GATE_PATHS = [
    ".github/*", ".pi/*", ".agents/*", ".claude/*", ".codex/*", "lint/*", "sgconfig.yml", "AGENTS.md",
    "*.cargo/*", "*rust-toolchain.toml", "*clippy.toml", "*rustfmt.toml", "*build.rs", "*.gitignore", "*.ignore",
]
RED = {"failure", "timed_out", "startup_failure", "action_required"}
FAILED_CHECKS = {"FAILURE", "TIMED_OUT", "STARTUP_FAILURE", "ACTION_REQUIRED", "ERROR"}
PENDING_STATES = {"PENDING", "EXPECTED"}
EVAL_COUNTS = ["passed", "total", "errors", "decision_correct", "interruptions", "verified"]


def plural(count, word):
    return f"{count} {word}{'' if count == 1 else 's'}"


def compare_eval(previous_eval, previous_failure, new):
    if new is None:
        return [], False, previous_eval, previous_failure
    if "failed" in new:
        if new["failed"] == previous_failure:
            return [], False, previous_eval, previous_failure
        return [f"📉 Eval failed to run: {new['failed']}"], True, previous_eval, new["failed"]
    counts = {key: new.get(key, 0) for key in EVAL_COUNTS}
    score = f"{counts['passed']}/{counts['total']} passed, {counts['interruptions']} unwanted interruptions, {counts['verified']} verified, {counts['errors']} errors"
    if previous_eval is None:
        return [f"Eval baseline ({new['model']}): {score}."], False, new, None
    old = {key: previous_eval.get(key, 0) for key in EVAL_COUNTS}
    if counts == old:
        recovered = ["Eval runs again."] if previous_failure else []
        return recovered, False, new, None
    worse = (
        counts["passed"] < old["passed"]
        or counts["decision_correct"] < old["decision_correct"]
        or counts["verified"] < old["verified"]
        or counts["interruptions"] > old["interruptions"]
        or counts["errors"] > old["errors"]
    )
    headline = "📉 Eval regressed" if worse else "Eval changed"
    return [f"{headline} ({new['model']}): {score}, was {old['passed']}/{old['total']} passed."], worse, new, None


def compare(previous, snapshot):
    lines, urgent = [], False
    first = previous is None
    previous = previous or {"main": {}, "open": {}, "merged": {}, "eval": None, "eval_failure": None}

    if first:
        lines.append(f"Watching {plural(len(snapshot['open']), 'open PR')}; main CI is {snapshot['main']['ci']}.")

    main_ci, before_ci = snapshot["main"]["ci"], previous["main"].get("ci")
    if main_ci in RED and before_ci not in RED:
        urgent = True
        lines.append(f"🔴 main is red ({main_ci}) at {snapshot['main']['sha'][:7]}.")
    elif not first and before_ci in RED and main_ci == "success":
        lines.append("main is green again.")

    if not first:
        for number, merged in snapshot["merged"].items():
            if number not in previous["merged"]:
                lines.append(f"Merged #{number} {merged['title']} (by {merged['by']}).")

    for number, pr in snapshot["open"].items():
        before = previous["open"].get(number, {})
        if pr["gate"] and not before.get("gate"):
            urgent = True
            reason = pr["gate"] if isinstance(pr["gate"], str) else "changes the checks or agent instructions"
            lines.append(f"⚠️ #{number} {pr['title']} {reason}.")
        if not pr["draft"] and before.get("draft", True):
            lines.append(f"Ready for review: #{number} {pr['title']}.")
        if pr["ci"] == "fail" and before.get("ci") != "fail":
            lines.append(f"CI failing on #{number} {pr['title']}.")

    eval_lines, eval_urgent, eval_state, failure = compare_eval(previous["eval"], previous.get("eval_failure"), snapshot["eval"])
    lines += eval_lines
    urgent = urgent or eval_urgent

    merged = dict(sorted({**previous["merged"], **snapshot["merged"]}.items(), key=lambda item: int(item[0]))[-200:])
    state = {"main": snapshot["main"], "open": snapshot["open"], "merged": merged, "eval": eval_state, "eval_failure": failure}
    return {"changed": bool(lines), "urgent": urgent, "text": "\n".join(f"- {line}" for line in lines), "state": state}


def gh(*args):
    return json.loads(subprocess.run(["gh", *args], capture_output=True, text=True, check=True).stdout)


def ci_state(checks):
    if any((check.get("conclusion") or "") in FAILED_CHECKS or (check.get("state") or "") in FAILED_CHECKS for check in checks):
        return "fail"
    if any((check.get("status") or "COMPLETED") != "COMPLETED" or (check.get("state") or "") in PENDING_STATES for check in checks):
        return "pending"
    return "pass"


def gate(pr):
    files = pr.get("files") or []
    if (pr.get("changedFiles") or 0) > len(files):
        return f"changes {pr['changedFiles']} files, too many to check for gate paths"
    return any(fnmatch(entry["path"], pattern) for entry in files for pattern in GATE_PATHS)


def evaluate(root):
    run = subprocess.run(
        ["cargo", "run", "--locked", "-q", "-p", "carry-agent", "--bin", "carry-evaluate"],
        cwd=root, capture_output=True, text=True,
    )
    summaries = [json.loads(line) for line in run.stdout.splitlines() if line.startswith("{") and '"total"' in line]
    if summaries:
        return summaries[-1]
    return {"failed": (run.stderr.strip().splitlines() or [f"exit {run.returncode}"])[-1]}


def take_snapshot(root, with_eval):
    main_sha = gh("api", "repos/{owner}/{repo}/commits/main")["sha"]
    runs = gh("run", "list", "--workflow", "CI", "--commit", main_sha, "--limit", "1", "--json", "conclusion,status,headSha")
    main_ci = (runs[0]["conclusion"] or "pending") if runs and runs[0]["status"] == "completed" else "pending"
    open_prs = gh("pr", "list", "--state", "open", "--limit", "100", "--json", "number,title,isDraft,files,changedFiles,statusCheckRollup,baseRefName")
    merged = gh("pr", "list", "--state", "merged", "--search", "sort:updated-desc", "--limit", "30", "--json", "number,title,mergedBy")
    return {
        "main": {"sha": main_sha, "ci": main_ci},
        "open": {
            str(pr["number"]): {
                "title": pr["title"],
                "ci": ci_state(pr.get("statusCheckRollup") or []),
                "gate": gate(pr),
                "draft": pr["isDraft"],
            }
            for pr in open_prs
        },
        "merged": {
            str(pr["number"]): {"title": pr["title"], "by": (pr.get("mergedBy") or {}).get("login", "unknown")}
            for pr in merged
        },
        "eval": evaluate(root) if with_eval else None,
    }


def main():
    parser = argparse.ArgumentParser(description="Report what changed in the repo since the last run. Prints nothing when nothing changed.")
    parser.add_argument("command", nargs="?", choices=["run", "compare"], default="run")
    parser.add_argument("--eval", action="store_true", help="also run the live carry-evaluate suite, which calls the model")
    parser.add_argument("--json", action="store_true", help="print changed, urgent and text as JSON")
    args = parser.parse_args()
    if args.command == "compare":
        payload = json.load(sys.stdin)
        json.dump(compare(payload["previous"], payload["snapshot"]), sys.stdout)
        return
    root = Path(subprocess.run(["git", "rev-parse", "--show-toplevel"], capture_output=True, text=True, check=True).stdout.strip())
    common = Path(subprocess.run(["git", "rev-parse", "--git-common-dir"], capture_output=True, text=True, check=True, cwd=root).stdout.strip())
    state_file = (root / common / "carry-digest.json").resolve()
    previous = json.loads(state_file.read_text()) if state_file.exists() else None
    result = compare(previous, take_snapshot(root, args.eval))
    state_file.write_text(json.dumps(result["state"]))
    if args.json:
        json.dump({key: result[key] for key in ("changed", "urgent", "text")}, sys.stdout)
    elif result["changed"]:
        print(("URGENT\n" if result["urgent"] else "") + result["text"])


if __name__ == "__main__":
    main()
