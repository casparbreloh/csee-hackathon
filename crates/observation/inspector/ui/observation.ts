type AppIdentity = { pid: number; bundle_id: string | null; name: string };
type FocusedElement = { role: string | null; label: string | null; value: string | null };
const kinds = ['accessibility_permission', 'app_activated', 'window_focused', 'element_focused', 'accessibility_unavailable'] as const;
export type Kind = typeof kinds[number];
export const sourceLabel = 'Live macOS';

export type Observation = {
  schema_version: 1;
  session_id: string;
  event_id: string;
  sequence: number;
  observed_at_ms: number;
  captured_at_ms: number;
  source: 'live_macos';
} & (
  | { kind: 'accessibility_permission'; granted: boolean }
  | { kind: 'app_activated'; app: AppIdentity }
  | { kind: 'window_focused'; app: AppIdentity; title: string | null }
  | { kind: 'element_focused'; app: AppIdentity; element: FocusedElement | null }
  | { kind: 'accessibility_unavailable'; app: AppIdentity; reason: string }
);

export function record(value: unknown): value is Record<string, unknown> {
  return value !== null && typeof value === 'object' && !Array.isArray(value);
}
const textOrNull = (value: unknown) => value === null || typeof value === 'string';
const uint = (value: unknown): value is number => typeof value === 'number' && Number.isSafeInteger(value) && value >= 0;
const timestamp = (value: unknown) => uint(value) && value <= 8_640_000_000_000_000;

export function isObservation(value: unknown): value is Observation {
  if (!record(value) || value.schema_version !== 1 || typeof value.session_id !== 'string' || typeof value.event_id !== 'string'
      || !uint(value.sequence) || !timestamp(value.observed_at_ms) || !timestamp(value.captured_at_ms) || value.source !== 'live_macos') return false;
  if (value.kind === 'accessibility_permission') return typeof value.granted === 'boolean';
  const app = value.app;
  if (!record(app) || !uint(app.pid) || !textOrNull(app.bundle_id) || typeof app.name !== 'string') return false;
  switch (value.kind) {
    case 'app_activated': return true;
    case 'window_focused': return textOrNull(value.title);
    case 'element_focused': return value.element === null || (record(value.element) && textOrNull(value.element.role) && textOrNull(value.element.label) && textOrNull(value.element.value));
    case 'accessibility_unavailable': return typeof value.reason === 'string';
    default: return false;
  }
}

export function appName(event: Observation) {
  return 'app' in event ? event.app.name : null;
}

export function summary(event: Observation) {
  switch (event.kind) {
    case 'accessibility_permission': return event.granted ? 'Accessibility access granted' : 'Accessibility access denied';
    case 'app_activated': return `${event.app.name} activated`;
    case 'window_focused': return event.title ?? 'Untitled window';
    case 'element_focused': return event.element?.label ?? event.element?.role ?? 'No focused element';
    case 'accessibility_unavailable': return event.reason;
  }
}

export function payload(event: Observation): [string, string | number | null][] {
  const { kind } = event;
  const app: [string, string | number | null][] = 'app' in event ? [['Bundle ID', event.app.bundle_id], ['Process ID', event.app.pid]] : [];
  switch (kind) {
    case 'accessibility_permission': return [['Permission', event.granted ? 'Granted' : 'Denied']];
    case 'app_activated': return app;
    case 'window_focused': return [['Title', event.title], ...app];
    case 'element_focused': return event.element ? [['Role', event.element.role], ['Label', event.element.label], ['Value', event.element.value], ...app] : [['Element', null], ...app];
    case 'accessibility_unavailable': return [['Reason', event.reason], ...app];
  }
}

export const formatTimestamp = (ms: number) => new Date(ms).toISOString();
export const formatJson = (event: Observation) => JSON.stringify(event, null, 2);
