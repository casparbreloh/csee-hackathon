import { deepStrictEqual } from "node:assert";
import { readFileSync } from "node:fs";
import { performance } from "node:perf_hooks";

type Target = { window: string; item: string };
type Event =
  | ({ kind: "ready" | "execute" } & Target)
  | { kind: "accept" | "focusChanged" };
type Decision = "silent" | "offer" | "approved" | "execute" | "blocked";
type Scenario = { name: string; events: Event[]; expected: Decision[] };

function replay(events: Event[]): Decision[] {
  let offer: Target | undefined;
  let approval: Target | undefined;

  return events.map((event) => {
    switch (event.kind) {
      case "ready":
        offer = event;
        approval = undefined;
        return "offer";
      case "accept":
        approval = offer;
        offer = undefined;
        return approval ? "approved" : "blocked";
      case "focusChanged":
        offer = undefined;
        approval = undefined;
        return "silent";
      case "execute": {
        const allowed = approval?.window === event.window && approval.item === event.item;
        offer = undefined;
        approval = undefined;
        return allowed ? "execute" : "blocked";
      }
    }
  });
}

const scenarios: Scenario[] = JSON.parse(readFileSync(process.argv[2], "utf8"));
for (const { name, events, expected } of scenarios) {
  deepStrictEqual(replay(events), expected, name);
}

const iterations = 5_000;
const batches = 25;
let executionCount = 0;
const samples: number[] = [];
for (let batch = 0; batch <= batches; batch++) {
  const start = performance.now();
  for (let iteration = 0; iteration < iterations; iteration++) {
    for (const { events } of scenarios) {
      for (const decision of replay(events)) {
        if (decision === "execute") executionCount++;
      }
    }
  }
  if (batch > 0) {
    samples.push(((performance.now() - start) * 1_000) / iterations);
  }
}
samples.sort((a, b) => a - b);
console.log(`TypeScript: ${scenarios.length} cases passed (${executionCount} execution decisions including warmup)`);
console.log(`Time per full fixture replay: p50 ${samples[12].toFixed(2)} µs, p95 ${samples[23].toFixed(2)} µs`);
