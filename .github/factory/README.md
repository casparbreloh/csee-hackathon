# Factory

Agents open PRs. The [Factory workflow](../workflows/factory.yml) merges the ones that are safe without a human reading the diff. It runs after every CI run on a PR and when a PR is marked ready or relabeled. It always runs `main`'s copy of [factory.py](factory.py) and never checks out PR code.

## Merge conditions

The factory squash-merges an open, non-draft PR into `main` when all of these hold:

1. CI passed for the head commit on Linux and macOS.
2. The branch is not behind `main`, so CI tested exactly the tree that lands.
3. The PR is in the auto tier or approved on its head commit by someone other than its author.
4. Nobody labeled it `hold`.

Each decision is a label, `factory: auto` or `factory: human`, plus one bot comment with the reasons.

## Tiers

A PR needs a human when it:

- touches a path in [review-paths.txt](review-paths.txt): the checks themselves, agent instructions, dependencies, the agent's decision and verification code, the adapters that write to Finder and Numbers, and Accessibility capture;
- deletes, renames or edits lines in an existing file under a `tests/` folder, fixtures included.

Everything else is the auto tier: new tests, tests appended to existing files, UI, observation logic, docs and examples.

## Limits

- Agents act with their human's GitHub credentials, so labels and approvals cannot prove a human acted. Approvals from the PR author do not count. The tiers and the watcher's alerts carry the trust, not the labels.
- Without branch protection, anyone with push access can still merge by hand. Require the `Rust`, `macOS` and `Merge gate` checks on `main` to close that.
- Merges made by GitHub Actions do not start CI on `main`. Condition 2 makes that run redundant.

[test_factory.py](test_factory.py) covers every decision. CI runs it.
