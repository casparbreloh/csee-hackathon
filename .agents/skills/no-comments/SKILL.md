---
name: no-comments
description: "Delete comments in a diff or files with a fresh Comment Sicko subagent, fix what they were excusing, and turn claimed constraints into types, tests or checks."
disable-model-invocation: true
---

# No comments

Comments go stale, cannot be enforced, and give the next agent an excuse to keep a workaround. Fix the code the comment was excusing. Put what we cannot change in Markdown.

Adapted from the `no-comments` skill and `comment-sicko` agent in Lauren Tan's [pstack](https://github.com/cursor/plugins/tree/main/pstack). See [LICENSE](LICENSE).

## Scope

Use the caller's files or diff. Otherwise use the current diff against `main`, including the working tree.

## Steps

1. Spawn one fresh subagent. Give it [comment-sicko.md](comment-sicko.md) verbatim and the scope. Do not restate or soften its rules. Defer to its fresh perspective.
2. Audit its report and diff. Reject application-code edits, scope escapes, invented flags and flags that misstate why a comment exists. Before accepting a kill or keep of an `IMPORTANT` or `do not remove` comment, trace the symbol yourself. If a kill is ambiguous, keep it dead. If you reject the report, revert it and rerun once with the failure named. If the rerun also fails, stop and report it open.
3. Fix trivial `MUST KILL` flags directly: delete the dead path, drop the parameter, rename, or call the real API. For anything that needs a new shape, sketch it once for the whole accepted set before writing code.
4. Make the smallest root-cause fix inside the scope. Remove every workaround the deleted comments defended. Never add a symptom guard. If the root cause is outside the scope, land the in-scope part and report the rest open.
5. For a `MOVE` flag, add the fact to the crate's Markdown docs unless they already say it.
6. Constraint comments say `do not remove`, `do not change wording` or `talk to X before changing`. Offer the cheapest encoding in scope: a type, a scenario in `tests/`, or a CI check. Wait for approval. Without approval, delete the comment and report the constraint open.
7. Run the [verification checks](../../../AGENTS.md#verification) for every crate you touched.
8. Report deletions, moves, reruns, fixes, encodings offered and made, unenforced constraints, and other open work.
