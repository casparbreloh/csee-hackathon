# Hackathon plan

## Goal

- Build native macOS task autocomplete: observe work across two apps, offer useful help, stay quiet when inappropriate, act on approval and verify completion.
- Demonstrate one fictional workflow end to end before expanding scope.

## Architecture

- Native Swift/AppKit/SwiftUI app for observations, offers, approval and macOS actions; one Rust core for orchestration and execution.
- Agent-first: the agent decides, executes actions directly, and selects or creates workflows on the fly.
- Separate workflow creation from execution. Fixed steps run without repeated model calls; the agent can take over, adapt and safely resume or finish the task.
- Direct actions and workflow steps share permissions, approval boundaries, execution history and verification.

## Team split

- **Teammate 1:** native UI, observations and native/Rust communication.
- **Teammate 2:** agent reasoning, context, workflow creation and takeover decisions.
- **Teammate 3:** workflow runtime, native action adapters and outcome verification.

## Build sequence

1. Choose the two apps and demo task; agree on actions, shared messages and native/Rust communication.
2. Build in parallel using recorded events, fake offers and sample action requests.
3. Integrate the smallest loop: real event → offer → approval → real action → verified result; use a fake decision initially.
4. Add model reasoning, dynamic workflow creation, fixed-step execution and one takeover/resume case.
5. Evaluate useful offers, interruptions, verified completion and latency; demo both helping and staying quiet.

- Details: [architecture charts](agent-architecture.md) and [team ownership](team-architecture.md).
