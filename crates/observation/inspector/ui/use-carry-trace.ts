import { useEffect, useState } from 'react';
import { record } from './observation';
import { decodeEvent, isTraceHeader, sequenceFollows, traceEvent, type InspectorMode, type TraceEvent, type TraceHeader } from './carry-trace-data';

export type Feed = {
  header?: TraceHeader; events: TraceEvent[];
  connection: 'connecting' | 'open' | 'ended' | 'disconnected';
  complete?: boolean; lossless?: boolean; missing: boolean;
};
const empty: Feed = { events: [], connection: 'connecting', missing: false };
const capacity = 8192;

export function useInspectorMode() {
  const [mode, setMode] = useState<InspectorMode>();
  useEffect(() => {
    const request = new AbortController();
    const update = (value: InspectorMode) => { if (!request.signal.aborted) setMode(value); };
    fetch('/api/inspector-mode', { cache: 'no-store', signal: request.signal })
      .then(async response => {
        if (!response.ok) return update({ mode: 'events' });
        const info: unknown = await response.json();
        if (record(info) && (info.mode === 'live-trace' || info.mode === 'saved-trace')) {
          return update({ mode: info.mode, filename: typeof info.filename === 'string' ? info.filename : undefined });
        }
        update({ mode: 'events' });
      })
      .catch(() => update({ mode: 'events' }));
    return () => request.abort();
  }, []);
  return mode;
}

export function useCarryTrace(mode: InspectorMode['mode']): Feed {
  const [feed, setFeed] = useState<Feed>(empty);
  useEffect(() => {
    if (mode === 'events') return;
    const stream = new EventSource('/api/carry-trace');
    let feed = { ...empty };
    let sequence = 0;
    let pending: TraceEvent[] = [];
    let timer: ReturnType<typeof setTimeout> | undefined;
    function flush() {
      clearTimeout(timer);
      timer = undefined;
      if (pending.length) {
        const events = feed.events.concat(pending);
        feed = { ...feed, events: events.slice(-capacity), missing: feed.missing || events.length > capacity };
        pending = [];
      }
      setFeed({ ...feed });
    }
    function disconnected() {
      stream.close();
      feed.connection = 'disconnected';
      flush();
    }
    stream.addEventListener('header', message => {
      const header = decodeEvent(message);
      if (!isTraceHeader(header) || feed.header) return disconnected();
      feed.header = header;
      feed.connection = 'open';
      flush();
    });
    stream.addEventListener('trace', message => {
      const event = traceEvent(decodeEvent(message));
      if (!event || !feed.header || event.run_id !== feed.header.run_id || event.sequence <= sequence) {
        feed.missing = true;
      } else {
        if (!sequenceFollows(event, sequence)) feed.missing = true;
        sequence = event.sequence;
        pending.push(event);
      }
      timer ??= setTimeout(flush, 0);
    });
    stream.addEventListener('end', message => {
      const end = decodeEvent(message);
      if (!record(end) || typeof end.complete !== 'boolean' || typeof end.lossless !== 'boolean' || !feed.header) return disconnected();
      stream.close();
      feed = { ...feed, connection: 'ended', complete: end.complete, lossless: end.lossless };
      flush();
    });
    stream.onerror = disconnected;
    return () => { clearTimeout(timer); stream.close(); };
  }, [mode]);
  return feed;
}
