# Team architecture overview

- Proposed split for three teammates; names and the demo workflow are still to be chosen.
- Build one desktop app with `observation` and `agent` libraries, not three independent services.
- The three crate skeletons exist; the modules and behavior below remain planned.
- Start with one fictional workflow across two Mac apps. Expand only after the complete loop works.

## High-level architecture

```mermaid
flowchart LR
    Person["Person"]
    Apps["Two target Mac apps"]
    Model["AI model"]

    subgraph Native["desktop crate"]
        UI["Offers, approval and progress<br/>Teammate 1"]
        NativeActions["Native action adapters<br/>Teammate 3"]
    end

    subgraph Observation["observation crate — Teammate 1"]
        Observe["Collect, parse, normalize and filter events"]
    end

    subgraph Core["agent crate — platform-independent Rust"]
        Agent["Agent and workflow creation<br/>Teammate 2"]
        Execute["Workflow runtime, actions and verification<br/>Teammate 3"]
    end

    Person <--> UI
    Apps --> Observe
    Observe -->|"Relevant events and current context"| Agent
    Agent <-->|"Offer and approval decision"| UI
    Agent <--> Model
    Agent -->|"Workflow definition or direct action"| Execute
    Execute -->|"Outcome or takeover request"| Agent
    Execute --> NativeActions
    NativeActions --> Apps
    Observe -->|"Fresh observations for verification"| Execute
    Execute -->|"Progress and results"| UI
```

## Ownership

| Owner | Responsibility | First independently testable deliverable |
|---|---|---|
| **Teammate 1: Observe and interact** | Desktop shell and future Rune UI, observation sources, event parsing/normalization/filtering, helpful offers, approval and progress UI. Supplies observations; does not decide the task or implement workflow execution. | Produce a structured event from the target app; display a fake offer and return approval/dismissal. |
| **Teammate 2: Reason and plan** | Rust agent loop, relevant context, when to help versus stay quiet, model integration, selecting/creating workflows and deciding what to do during takeover. Does not implement app-specific clicks or the workflow runner. | Given recorded events, produce an offer and a valid plan using a small agreed tool set. |
| **Teammate 3: Execute and verify** | Rust workflow runtime, checkpoints, action dispatch, native action adapters, permission/approval enforcement and outcome verification. Executes both fixed workflow steps and direct agent actions. Does not choose when to interrupt the person. | Execute one approved action in a target app, verify the result and return a structured outcome. |

- Teammates 2 and 3 share `crates/agent`: **reasoning/planning** versus **workflow/action execution**.
- Teammate 1 owns `crates/observation`. It reports what happened; task inference belongs in `agent`. Verification consumes the same observations rather than starting duplicate watchers.
- Teammates 1 and 3 share `crates/desktop`: **shell/UI** versus **native action adapters**. Teammate 1 owns application startup and wiring; teammate 2 owns agent-loop coordination.
- Teammate 2 coordinates evaluation results; everyone records events, decisions, action outcomes and timings. Compare helpful offers, interruptions, verified completion and latency.

## Agree on these boundaries first

- **Observation:** what changed, which app/context it belongs to and when it was observed. Avoid sending unrestricted desktop content to the model.
- **Offer and decision:** suggested task, intended scope, approval or dismissal, and cancellation.
- **Workflow definition:** inputs, fixed steps, expected outcomes and explicit points where the agent may take control. Creation is separate from execution; generated plans use only supported actions.
- **Action request and outcome:** action, target, parameters, approved scope, result and verification evidence. Both direct agent actions and workflow steps use this same execution boundary.
- **Run state and handover:** completed steps, current checkpoint and reason for takeover. Pause before handing control to the agent; resume only after checking the remaining workflow's assumptions.

## How to build together

1. **Together:** choose the two apps, the fictional task, the smallest useful action set and platform adapter boundaries. Agree on sample messages before parallel implementation.
2. **In parallel:** teammate 1 uses fake offers; teammate 2 uses recorded events and a fake executor; teammate 3 uses approved sample commands and observation fixtures.
3. **First integration:** real observed event → fake decision → offer → approval → real action → verified result. Establish this thin end-to-end loop before adding sophistication.
4. **Then:** plug in agent reasoning and on-the-fly workflow creation; add fixed-step execution and one demonstrated takeover/resume case.
5. **Demo:** show a useful offer, a stay-quiet case, approved execution and recovery from an unexpected result. Do not spend the hackathon building a general-purpose workflow platform.

- Shared changes to the agreed messages need a short team check; keep integration frequent rather than merging three finished subsystems at the end.
- [Detailed agent/workflow charts](agent-architecture.md) describe the proposed execution model.
