# Digest

[digest.py](digest.py) reports what changed in the repo since its last run and prints nothing otherwise, so a loop or cron job can call it often:

```sh
python3 .github/digest/digest.py          # merges, PRs ready for review, failing CI, red main
python3 .github/digest/digest.py --eval   # also runs the live carry-evaluate suite, which calls the model
python3 .github/digest/digest.py --json   # {"changed", "urgent", "text"} for notifiers
```

It watches every open PR, stacked ones included, and `main`'s CI for its current commit. It marks a digest `URGENT` when:

- `main` turns red;
- a PR changes the checks or agent instructions, or has too many files to check;
- the eval fails to run, passes or verifies fewer cases, or interrupts or errors more. Latency alone is not a change.

Each event is reported once. State lives in the clone's Git directory, shared by its worktrees. [test_digest.py](test_digest.py) covers the comparisons and the snapshot against a fake `gh`. CI runs it.
