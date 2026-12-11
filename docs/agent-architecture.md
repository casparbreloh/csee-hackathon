# Agent-first task autocomplete

- Proposed architecture, not an implemented system.
- Goal: notice useful opportunities across Mac apps, offer help at the right moment, act on approval and verify completion. Stay quiet when an offer would interrupt.
- `observation` collects, parses, normalizes and filters desktop events. The platform-independent `agent` crate owns orchestration, workflow creation/execution and action permissions. `desktop` hosts the future Rune UI and native action adapters.
- The agent can execute actions directly, select an existing workflow or create a workflow on the fly.
- Workflow creation and execution are separate responsibilities inside the same engine, not separate services.
- Execution is semi-deterministic: fixed steps run without repeated model calls; explicit reasoning points or unexpected outcomes can transfer control to the agent.
- [Hackathon brief](../../make-it-hackathon/README.md).

## 1. General architecture

```mermaid
flowchart LR
    User["Person working across Mac apps"]
    Observer["observation crate<br/>Collect, parse, normalize and filter events"]
    Model["AI model<br/>Reasoning when needed"]
    Mac["Mac apps"]

    subgraph Core["agent crate — one Rust execution engine"]
        Agent["Agent loop<br/>Decisions and direct action execution"]
        Context["Context and execution history"]
        Author["Workflow creation<br/>Compose or adapt a definition"]
        Runtime["Workflow runtime<br/>Fixed steps and checkpoints"]
        Actions["Shared action executor<br/>Permissions and approval checks"]

        Agent <--> Context
        Agent --> Author
        Author -->|"Validated definition"| Runtime
        Agent -->|"Select, start or resume"| Runtime
        Runtime -->|"Pause and hand over"| Agent
        Agent -->|"Execute directly"| Actions
        Runtime -->|"Execute fixed steps"| Actions
        Actions -->|"Outcomes"| Context
    end

    Mac --> Observer
    Observer -->|"Observed events"| Agent
    Agent <-->|"Offer help and obtain approval"| User
    Agent <--> Model
    Actions -->|"Native macOS action adapters"| Mac
```

## 2. Workflow creation versus execution

- Creation produces a definition; execution produces a run with inputs, history and observed outcomes.
- A generated workflow may be a temporary plan for this task. Saving it for reuse or attaching automatic triggers is a separate decision.
- A running definition is not silently rewritten: pause, validate a revision and choose a safe resume checkpoint.

```mermaid
flowchart TD
    Goal["Agent understands a goal"] --> Choice{"How should the agent act?"}
    Choice -->|"Small or exploratory task"| Direct["Execute actions directly"]
    Choice -->|"Known procedure"| Existing["Select existing workflow"]
    Choice -->|"New repeatable sequence"| Create["Compose workflow on the fly"]

    subgraph Creation["Creation responsibility"]
        Create --> Definition["Define steps, inputs, conditions<br/>and agent reasoning points"]
        Definition --> Validate["Validate available actions<br/>and workflow structure"]
        Existing --> Validate
        Validate --> Valid{"Definition valid?"}
        Valid -->|"No"| Revise["Agent revises definition"]
        Revise --> Definition
    end

    subgraph Execution["Execution responsibility"]
        Valid -->|"Yes"| Run["Create run from accepted definition"]
        Run --> Steps["Execute fixed steps"]
        Steps --> Observe["Verify expected outcomes"]
        Observe --> Result{"Continue, finish or adapt?"}
        Result -->|"Continue"| Steps
        Result -->|"Finish"| Done["Report verified outcome"]
        Result -->|"Adapt"| Pause["Pause and hand control to agent"]
    end

    Direct --> Actions["Shared permission-checked action executor"]
    Steps --> Actions
    Pause --> Adapt["Agent acts directly or revises remaining plan"]
    Adapt --> Direct
    Adapt --> Definition
```

## 3. Semi-deterministic control

- The agent owns orchestration without requiring model reasoning for every event or fixed step.
- Takeover pauses workflow execution before the agent acts; both use the same history to avoid repeating completed actions.
- Resuming requires checking that the workflow's assumptions still hold.

```mermaid
stateDiagram-v2
    [*] --> Observing
    Observing --> Assessing: Relevant Mac event or user instruction
    Assessing --> Observing: Stay quiet
    Assessing --> Offering: Useful opportunity to help
    Offering --> Observing: Dismissed or no longer relevant
    Offering --> AgentControl: Person approves

    state "Agent controls execution" as AgentControl
    state "Fixed workflow executes" as FixedWorkflow
    state "Workflow paused at checkpoint" as Paused

    AgentControl --> AgentControl: Execute action and observe result
    AgentControl --> FixedWorkflow: Select or create a validated workflow
    FixedWorkflow --> FixedWorkflow: Execute next fixed step
    FixedWorkflow --> Paused: Reasoning point, unexpected event or requested takeover
    Paused --> AgentControl: Transfer context and control
    AgentControl --> FixedWorkflow: Resume at validated checkpoint

    AgentControl --> Observing: Completed or cancelled
    FixedWorkflow --> Observing: Completed or cancelled
```

## 4. Observe, offer, act and verify

- Creating a plan does not authorize actions; direct and workflow execution share approval boundaries.
- If takeover would exceed the approved scope, ask again before acting.

```mermaid
sequenceDiagram
    participant Mac as Mac apps
    participant Agent as Agent loop in Rust
    participant User as Person
    participant Author as Workflow creation in Rust
    participant Runtime as Workflow runtime in Rust
    participant Actions as Action executor in Rust

    Mac-->>Agent: Observed event and context
    Agent->>Agent: Assess usefulness and interruption cost

    alt Not a useful moment
        Agent->>Agent: Stay quiet and keep observing
    else Useful opportunity
        Agent->>User: Offer a specific task and scope
        User-->>Agent: Approve or dismiss
        break Offer dismissed
            Agent->>Agent: Return to observing
        end

        alt Direct agent action
            Agent->>Actions: Execute action within approved scope
            Actions->>Mac: Perform permitted action
            Mac-->>Agent: Observed result
        else Workflow execution
            Agent->>Author: Select, compose or adapt a workflow
            Author->>Author: Validate definition
            Author-->>Agent: Accepted definition or errors to revise
            Agent->>Runtime: Start run from accepted definition
            Runtime->>Actions: Execute permitted fixed steps
            Actions->>Mac: Perform actions within approved scope
            Mac-->>Runtime: Observed outcomes

            opt Agent takeover needed
                Runtime->>Runtime: Pause and record checkpoint
                Runtime->>Agent: Hand over context and outcomes
                Agent->>Actions: Execute adaptive actions within approval boundaries
                Actions->>Mac: Perform permitted actions
                Mac-->>Agent: Observed results
                Agent->>Runtime: Resume safely or close the paused run
            end
            Runtime-->>Agent: Final run state and outcomes
        end

        Agent->>Agent: Verify completion against the goal
        Agent-->>User: Report completed, incomplete or failed outcome
    end
```
