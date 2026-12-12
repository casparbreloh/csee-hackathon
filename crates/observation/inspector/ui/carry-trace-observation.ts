import { appName, isObservation, payload, record, summary, type Observation } from './observation';

type ExtraKind = 'field_focused' | 'field_value' | 'field_left' | 'table_read' | 'file_moved' | 'file_selected';
type ExtraObservation = Record<string, unknown> & { kind: ExtraKind; event_id: string; observed_at_ms: number };
export type InputObservation = Observation | ExtraObservation;

const limit = 4096;
const timestamp = (value: unknown) => typeof value === 'number' && Number.isSafeInteger(value) && value >= 0 && value <= 8640000000000000;
const text = (value: unknown) => typeof value === 'string' ? value : null;

export function isInputObservation(value: unknown): value is InputObservation {
  if (isObservation(value)) return true;
  if (!record(value) || value.schema_version !== 1 || value.source !== 'live_macos' || typeof value.event_id !== 'string'
    || typeof value.session_id !== 'string' || !timestamp(value.observed_at_ms)) return false;
  switch (value.kind) {
    case 'file_moved': return typeof value.from === 'string' && typeof value.to === 'string';
    case 'file_selected': return typeof value.path === 'string';
    case 'field_focused': return record(value.field);
    case 'field_value':
    case 'field_left': return value.value === null || typeof value.value === 'string';
    case 'table_read': return record(value.table) && Array.isArray(value.table.rows);
    default: return false;
  }
}

export function inputApp(item: InputObservation) {
  if (isObservation(item)) return appName(item);
  return record(item.app) ? text(item.app.name) : null;
}

export function inputPayload(item: InputObservation): [string, string | number | null][] {
  if (isObservation(item)) return payload(item);
  switch (item.kind) {
    case 'file_moved': return [['From', text(item.from)], ['To', text(item.to)]];
    case 'file_selected': return [['Path', text(item.path)]];
    case 'field_focused': return [['Window', text(item.window_title)], ['Label', record(item.field) ? text(item.field.label) : null],
      ['Value', record(item.field) ? text(item.field.value) : null]];
    case 'field_value':
    case 'field_left': return [['Value', text(item.value)]];
    case 'table_read': {
      if (!record(item.table)) return [];
      const rows = JSON.stringify(item.table.rows);
      return [['Document', text(item.table.document)], ['Table', text(item.table.table)], ['Selection', JSON.stringify(item.table.selection) ?? null],
        ['Rows', rows.length > limit ? `${rows.slice(0, limit)}… (truncated)` : rows]];
    }
  }
}

export function inputSummary(item: InputObservation) {
  if (isObservation(item)) return summary(item);
  if (item.kind === 'table_read') return record(item.table) ? text(item.table.table) : null;
  return inputPayload(item).map(([, value]) => value).join(' ');
}
