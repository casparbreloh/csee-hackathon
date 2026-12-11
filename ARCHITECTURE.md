# Carry architecture

Carry aims to recognize a recurring task across two Mac apps, offer help when it would be useful, and verify the outcome after the user accepts. Start with one fictional workflow drawn from the [Marble brief and demonstrations](https://github.com/marble-company/make-it-hackathon).

## Components and ownership

| Component | Responsibility | Owner |
| --- | --- | --- |
| [Observation](crates/observation) | Collect, parse, filter, and normalize recorded demonstrations and live desktop events into ordered observations. Preserve the source app, item, and time so the agent can recognize a familiar task. Keep platform-specific observation sources here. | Teammate 1 |
| [Agent](crates/agent) | Interpret observations, decide when to offer help, and execute an accepted goal. Keep reasoning, workflow definitions, execution, and verification platform-independent. | Teammate 2 owns reasoning and workflow creation. Teammate 3 owns execution and verification. |
| [Desktop](crates/desktop) | Wire the app together, present offers in Rune, and provide native macOS reads and actions. | Teammate 1 owns the UI and wiring. Teammate 3 owns action adapters. |

## From observation to a verified result

1. **Decide.** Compare current activity with recorded work. Wait when the user is busy, ask when a detail is missing, or offer a specific outcome for the current item.
2. **Accept.** Tab accepts the visible offer. Recheck the item and relevant values before acting. Dismissing an offer returns Carry to observation.
3. **Execute.** The agent can choose or create a workflow with fixed steps and expected effects. Those steps run without model calls between them. For an unfamiliar task, the agent can use a model to choose the next action from each fresh observation.
4. **Verify.** Both paths use the same action adapters, approved scope, and execution history. If a step has an unexpected effect, pause and inspect the desktop before retrying or resuming. Ask again if the goal expands. Report success only when a fresh observation confirms the agreed outcome in the destination app.

## First milestone

Connect one real desktop event to an offer, a Tab acceptance, one native action, and a verified result. A fixed decision is enough to test that handoff. Then exercise model-driven execution and workflow replay on the same fixtures, including a case where Carry should stay quiet. Compare offer accuracy, interruptions, verified completion, and latency in [Langfuse](https://langfuse.com/docs/evaluation/overview).
