import { record, type Observation } from './observation';

const maxEvents = 4096;
const maxBytes = 4 * 1024 * 1024;
const encoder = new TextEncoder();
type Cursor = Pick<Observation, 'session_id' | 'sequence'>;
export type ReplayContext = Cursor & { kind: 'purchase_replay_context'; schema_version: 1; last_event_id: string };

export function isReplayContext(value: unknown): value is ReplayContext {
  return record(value) && value.kind === 'purchase_replay_context' && value.schema_version === 1
    && typeof value.session_id === 'string' && typeof value.last_event_id === 'string'
    && typeof value.sequence === 'number' && Number.isSafeInteger(value.sequence) && value.sequence >= 0;
}

export type RecordingStatus = { status: 'idle' } | { status: 'recording' | 'ready'; count: number } | { status: 'incomplete'; reason: string };

export class SessionRecording {
  private cursor: Cursor | null = null;
  private context: ReplayContext | null = null;
  private profiles: Record<string, unknown> | null = null;
  private take: { lines: string[]; bytes: number; count: number } | null = null;
  status: RecordingStatus = { status: 'idle' };
  available = false;

  connect(context: ReplayContext | null, profiles: Record<string, unknown> | null) {
    this.profiles = profiles;
    this.context = context;
    this.cursor = context?.sequence ? context : null;
    this.available = true;
  }

  interrupt(reason: string) {
    this.available = false;
    this.cursor = null;
    this.context = null;
    if (this.status.status === 'recording') this.incomplete(reason);
  }

  receive(event: Observation, context: ReplayContext | null) {
    const matches = context !== null && context.session_id === event.session_id && context.sequence === event.sequence
      && context.last_event_id === event.event_id;
    if (this.profiles && !matches) {
      this.interrupt('Events were missed.');
      return false;
    }
    const previous = this.cursor;
    this.cursor = { session_id: event.session_id, sequence: event.sequence };
    this.context = context;
    this.available = true;
    if (this.status.status !== 'recording' || !this.take) return true;
    if ((previous && (previous.session_id !== event.session_id || previous.sequence + 1 !== event.sequence))
        || (!previous && this.profiles && event.sequence !== 1)) {
      this.incomplete('Events were missed.');
      return false;
    }
    const row = JSON.stringify(event) + '\n';
    const bytes = encoder.encode(row).byteLength;
    if (this.take.count >= maxEvents || this.take.bytes + bytes > maxBytes) {
      this.incomplete('Recording limit reached.');
      return true;
    }
    this.take.lines.push(row);
    this.take.bytes += bytes;
    this.take.count++;
    this.status = { status: 'recording', count: this.take.count };
    return true;
  }

  start() {
    if (!this.available || this.status.status === 'recording') return;
    const header = this.context ? JSON.stringify({ ...this.context, profiles: this.profiles }) + '\n' : '';
    const bytes = encoder.encode(header).byteLength;
    if (bytes >= maxBytes) {
      this.incomplete('Recording limit reached.');
      return;
    }
    this.take = { lines: header ? [header] : [], bytes, count: 0 };
    this.status = { status: 'recording', count: 0 };
  }

  stop() {
    if (this.status.status !== 'recording' || !this.take) return;
    if (this.take.count === 0) this.incomplete('No new events.');
    else this.status = { status: 'ready', count: this.take.count };
  }

  exportLines(): string[] | null {
    return this.status.status === 'ready' ? this.take?.lines ?? null : null;
  }

  private incomplete(reason: string) {
    this.take = null;
    this.status = { status: 'incomplete', reason };
  }
}

export function downloadRecording(lines: string[]) {
  const url = URL.createObjectURL(new Blob(lines, { type: 'application/x-ndjson' }));
  const link = document.createElement('a');
  link.href = url;
  link.download = 'carry-session.ndjson';
  link.click();
  window.setTimeout(() => URL.revokeObjectURL(url), 1000);
}
