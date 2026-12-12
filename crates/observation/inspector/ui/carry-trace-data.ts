import { record } from './observation';
import { isInputObservation, type InputObservation } from './carry-trace-observation';

export type InspectorMode = { mode: 'events' | 'live-trace' | 'saved-trace'; filename?: string };
export type TraceHeader = { record: 'header'; version: 2; run_id: string; started_unix_us: number };
export type Fact = Record<string, unknown> & { kind: string };
export type TraceEvent = {
  run_id: string; sequence: number; elapsed_us: number; emitter: string; attempt_id: number | null;
  cause: { session_id: string; observation_id: string; evidence_event_ids: string[] } | null;
  agent_trace_id: string | null; fact: Fact;
};
export type TraceRun = {
  header: TraceHeader; events: TraceEvent[]; complete: boolean; lossless: boolean; filename?: string;
};
export type TraceInputs = { observations: Map<string, InputObservation>; incomplete: boolean; filename: string };
export type TraceInputNode = { title: string; observation_id: string | null; seen: boolean };

export function traceInputNodes(value: unknown): TraceInputNode[] {
  if (!Array.isArray(value)) return [];
  return value.filter((input): input is TraceInputNode => record(input) && typeof input.title === 'string'
    && nullableString(input.observation_id) && typeof input.seen === 'boolean');
}
const maxBytes = 32 * 1024 * 1024;
const uint = (value: unknown): value is number => typeof value === 'number' && Number.isSafeInteger(value) && value >= 0;
const nullableString = (value: unknown): value is string | null => value === null || typeof value === 'string';

export function isTraceHeader(input: unknown): input is TraceHeader {
  return record(input) && input.record === 'header' && input.version === 2
    && typeof input.run_id === 'string' && input.run_id.length > 0 && uint(input.started_unix_us);
}

function isTraceEvent(value: unknown): value is TraceEvent {
  if (!record(value) || typeof value.run_id !== 'string' || !uint(value.sequence) || value.sequence === 0 || !uint(value.elapsed_us)
    || typeof value.emitter !== 'string' || !nullableString(value.agent_trace_id) || (value.attempt_id !== null && !uint(value.attempt_id))
    || !record(value.fact) || typeof value.fact.kind !== 'string') return false;
  if (value.cause === null) return true;
  return record(value.cause) && typeof value.cause.session_id === 'string' && typeof value.cause.observation_id === 'string'
    && Array.isArray(value.cause.evidence_event_ids) && value.cause.evidence_event_ids.every(id => typeof id === 'string');
}

export function traceEvent(value: unknown): TraceEvent | undefined {
  if (record(value) && value.record === 'event' && isTraceEvent(value.event)) return value.event;
}

export function sequenceFollows(event: TraceEvent, sequence: number) {
  const fact = event.fact;
  const advance = fact.kind === 'gap' && fact.reason === 'retention' && uint(fact.missed) && fact.missed > 0 ? fact.missed : 1;
  return sequence + advance === event.sequence;
}

function json(line: string, index: number): unknown {
  try { return JSON.parse(line); }
  catch { throw new Error(`Invalid NDJSON at line ${index + 1}.`); }
}

async function readFile(file: File) {
  if (file.size > maxBytes) throw new Error('Inspector files must be 32 MiB or smaller.');
  return (await file.text()).split('\n');
}

export async function readTraceRecording(file: File): Promise<TraceRun> {
  const lines = await readFile(file);
  const header = json(lines[0] ?? '', 0);
  if (!isTraceHeader(header)) throw new Error('Expected a Carry trace version 2 header.');
  const events: TraceEvent[] = [];
  let sequence = 0;
  let complete = false;
  for (let index = 1; index < lines.length - 1; index++) {
    const value = json(lines[index]!, index);
    if (complete) throw new Error('Unexpected data after recording completion.');
    const event = traceEvent(value);
    if (event?.run_id === header.run_id && sequenceFollows(event, sequence)) {
      events.push(event);
      sequence = event.sequence;
    } else if (record(value) && value.record === 'complete' && value.last_sequence === sequence) complete = true;
    else throw new Error(`Invalid Carry trace record at line ${index + 1}.`);
  }
  if (complete && lines.at(-1)) throw new Error('Unexpected data after recording completion.');
  return { header, events, complete, lossless: complete && !events.some(event => event.fact.kind === 'gap'), filename: file.name };
}

export async function readTraceInputs(file: File, runId: string): Promise<TraceInputs> {
  const lines = await readFile(file);
  const header = json(lines[0] ?? '', 0);
  if (!record(header) || header.record !== 'header' || header.version !== 1 || typeof header.run_id !== 'string')
    throw new Error('Expected a Carry inputs version 1 header.');
  if (header.run_id !== runId) throw new Error('Inputs belong to a different Carry run.');
  const observations = new Map<string, InputObservation>();
  let complete = false;
  let missed = 0;
  for (let index = 1; index < lines.length - 1; index++) {
    const value = json(lines[index]!, index);
    if (complete || !record(value)) throw new Error(`Invalid Carry input record at line ${index + 1}.`);
    if (value.record === 'input' && record(value.input)) {
      if (value.input.kind === 'observation') {
        if (!isInputObservation(value.input.event)) throw new Error(`Invalid observation at line ${index + 1}.`);
        const event = value.input.event;
        if (observations.has(event.event_id)) throw new Error(`Duplicate observation ID at line ${index + 1}.`);
        observations.set(event.event_id, event);
      }
    } else if (value.record === 'complete' && uint(value.missed)) {
      complete = true;
      missed = value.missed;
    } else throw new Error(`Invalid Carry input record at line ${index + 1}.`);
  }
  if (complete && lines.at(-1)) throw new Error('Unexpected data after input completion.');
  return { observations, incomplete: !complete || missed > 0, filename: file.name };
}

export function decodeEvent(event: MessageEvent): unknown {
  try { return JSON.parse(event.data); }
  catch { return undefined; }
}

export const field = (value: unknown) => typeof value === 'string' || typeof value === 'number' ? String(value) : undefined;
export const words = (value: string) => value.replace(/[-_]+/g, ' ').replace(/\b(?!to\b)\w/g, letter => letter.toUpperCase());
export const elapsed = (us: number) => `+${(us / 1000000).toFixed(3)} s`;

export function inputLabel(value: string) {
  const [app, signal] = value.split('.');
  if (!app || !signal || !/^[a-z_]+\.[a-z_]+$/.test(value)) return value;
  return `${words(app)} ${signal.replaceAll('_', ' ').replace(/\bid\b/g, 'ID')}`;
}

export function nextInputLabel(value: string) {
  const label = inputLabel(value);
  return label === value ? value : `Waiting for ${label}`;
}

export function eventLabel({ fact }: TraceEvent) {
  switch (fact.kind) {
    case 'matched': return fact.workflow === 'numbers-to-finder' ? 'Request IDs matched in Numbers and Finder'
      : fact.workflow === 'finder-to-numbers' ? 'Request IDs matched in Finder and Numbers'
      : fact.workflow === 'mail-to-numbers' ? 'Request IDs matched in Mail and Numbers'
      : `${words(field(fact.workflow) ?? 'Workflow')} matched`;
    case 'proposed': return fact.source === 'learned' ? 'Learned routine matched' : 'Workflow proposed a suggestion';
    case 'inputs': return 'Detection inputs recorded';
    case 'held': return `Held: ${words(field(fact.reason) ?? 'unknown reason')}`;
    case 'dropped': return `Dropped: ${words(field(fact.reason) ?? 'unknown reason')}`;
    case 'ready': return 'Suggestion ready';
    case 'presentation': return ({ shown: 'Suggestion shown', tab: 'Tab pressed', esc: 'Escape pressed', expired: 'Suggestion expired',
      interrupted: 'Suggestion interrupted', unavailable: 'Suggestion unavailable' } as Record<string, string>)[field(fact.action) ?? ''] ?? 'Presentation';
    case 'acceptance': return `Acceptance: ${field(fact.result) ?? 'unknown'}`;
    case 'effect': return `${words(field(fact.stage) ?? 'effect')} ${field(fact.result) ?? 'reported'}`;
    case 'execution_finished': return fact.verified === true ? 'All effects verified' : 'Not all effects verified';
    case 'gap': return `${field(fact.missed) ?? 'Some'} events missing`;
    default: return words(fact.kind);
  }
}

export type Attempt = { id: number; events: TraceEvent[] };
export type TimelineRow = Attempt | TraceEvent;
export type Outcome = 'Held' | 'Dropped' | 'Shown' | 'Dismissed' | 'Verified' | 'Accepted' | 'Unverified' | 'In progress';

export function groupTimeline(events: TraceEvent[]) {
  const attempts = new Map<number, Attempt>();
  const timeline: TimelineRow[] = [];
  for (const event of events) {
    if (event.fact.kind === 'watch' || event.fact.kind === 'watch_cleared') continue;
    const id = event.attempt_id;
    if (id === null) { timeline.push(event); continue; }
    const existing = attempts.get(id);
    if (existing) { existing.events.push(event); continue; }
    const attempt = { id, events: [event] };
    attempts.set(id, attempt);
    timeline.push(attempt);
  }
  return { attempts, timeline };
}

export function attemptOutcome({ events }: Attempt): Outcome {
  let label: Outcome = 'In progress';
  for (const { fact } of events) {
    if (fact.kind === 'held') label = 'Held';
    else if (fact.kind === 'dropped') label = 'Dropped';
    else if (fact.kind === 'ready') label = 'In progress';
    else if (fact.kind === 'presentation') {
      if (fact.action === 'shown') label = 'Shown';
      else if (fact.action === 'tab') label = 'Accepted';
      else if (fact.action === 'esc') label = 'Dismissed';
      else if (['expired', 'interrupted', 'unavailable'].includes(String(fact.action))) label = 'Dropped';
    } else if (fact.kind === 'acceptance') label = fact.result === 'passed' ? 'Accepted' : 'Unverified';
    else if (fact.kind === 'effect' && (fact.result === 'rejected' || fact.result === 'error')) label = 'Unverified';
    else if (fact.kind === 'execution_finished' && typeof fact.verified === 'boolean') label = fact.verified ? 'Verified' : 'Unverified';
  }
  return label;
}

export function attemptTitle({ events }: Attempt) {
  const match = events.find(event => event.fact.kind === 'matched');
  if (typeof match?.fact.workflow === 'string') return words(match.fact.workflow);
  if (events.some(event => event.fact.kind === 'proposed' && event.fact.source === 'learned')) return 'Learned routine';
  return 'Source not recorded';
}

export function evidenceIds({ cause, fact }: TraceEvent) {
  const inputIds = fact.kind === 'inputs' ? traceInputNodes(fact.inputs).flatMap(input => input.observation_id || []) : [];
  return [...new Set([...(cause?.evidence_event_ids ?? []), ...inputIds].filter(Boolean))];
}
