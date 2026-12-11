# Factory

Agents open PRs. The [Factory workflow](../workflows/factory.yml) merges the ones that are safe without a human reading the diff. Each run sweeps every open PR into `main`, one run at a time. Runs start after every CI run, when a PR into `main` changes draft state or labels, every 30 minutes, and on demand. A run always executes `main`'s copy of [factory.py](factory.py) and never checks out PR code. PRs from forks are ignored.

## Merge conditions

The factory squash-merges an open, non-draft PR into `main` when all of these hold:

1. CI passed for the head commit on Linux and macOS.
2. The branch is not behind `main`, and `main` has not moved since that check, so CI tested exactly the tree that lands.
3. The PR is in the auto tier, or someone other than its author approved its head commit and no reviewer's latest review requests changes.
4. Nobody labeled it `hold`.

After a merge it starts CI on `main`, because merges made with the workflow token start no push runs. Each PR gets a `factory: auto` or `factory: human` label and one bot comment that says what happened and why. A failed merge is reported there and the sweep moves on.

## Tiers

A PR needs a human when it:

- touches a path in [review-paths.txt](review-paths.txt): the checks and their configuration, any `.toml`, `.yml`, lock file, `build.rs`, ignore file or `package.json`, agent instructions, the agent's decision and verification code, the Finder and Numbers adapters, Swift and AppleScript, and Accessibility capture;
- deletes, renames or changes any existing file under a `tests/` folder, fixtures included;
- changes more files than the API lists, so some could not be checked.

Everything else is the auto tier: new test files, UI, observation logic, docs and examples.

## Limits

- Agents act with their human's GitHub credentials, so labels and approvals cannot prove a human acted. Author approvals do not count. A second account would. The tiers and the watcher's alerts carry the trust, not the labels.
- Without branch protection, anyone with push access can still merge by hand, and a hand merge can race a factory merge. Require the `Rust` and `macOS` checks on `main`, with branches up to date, to close both. Do not require `Merge gate`: it runs on `main`, not on PR heads.
- An approval starts no run. The next CI run, label change or half-hourly sweep picks it up.
- The workflow token cannot merge changes to `.github/workflows`, so a human merges those.

[test_factory.py](test_factory.py) covers every decision and the sweep against a fake `gh`. CI runs it.
