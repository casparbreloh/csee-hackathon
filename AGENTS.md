# AGENTS.md

We're building native macOS task autocomplete for the CSEE × OpenAI hackathon. Start with one fictional workflow across two Mac apps. Offer help at a natural pause, ask one focused question when the next step is unclear, and verify the result after the user accepts.

- Use the [Marble track brief and sample traces](https://github.com/marble-company/make-it-hackathon) to design the workflow. Start with Swift, AppKit, and SwiftUI, and check that macOS Accessibility can read and verify the controls the demo depends on.
- Match known workflow steps locally. If a branch needs a model, use [Structured Outputs](https://developers.openai.com/api/docs/guides/structured-outputs?api-mode=responses) for a bounded decision. Keep approval and execution in the app.
- Use [Langfuse tracing](https://langfuse.com/docs/observability/get-started) and [evaluation](https://langfuse.com/docs/evaluation/overview) to compare a baseline and an improved version on the same fictional cases. Measure correct offers, unwanted interruptions, verified results, and time from acceptance to completion.
