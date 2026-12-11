import { useEffect, useReducer, useState } from 'react';
import { appName, isObservation, isPurchaseObservation, record, type BufferedEvent } from './observation';

export const capacity = 250;
export type Filters = { search: string; app: string | null; kind: string | null; source: string | null };
export const emptyFilters: Filters = { search: '', app: null, kind: null, source: null };
type State = { events: BufferedEvent[]; snapshot: BufferedEvent[] | null; selected: string | null };
type Action = { type: 'receive'; event: BufferedEvent } | { type: 'select'; id: string } | { type: 'toggle' } | { type: 'clear' };
const initial: State = { events: [], snapshot: null, selected: null };

function retainSelection(events: BufferedEvent[], selected: string | null) {
  return events.some(({ observation }) => observation.event_id === selected) ? selected : null;
}
function reducer(state: State, action: Action): State {
  switch (action.type) {
    case 'receive': {
      const events = [action.event, ...state.events].slice(0, capacity);
      return { ...state, events, selected: state.snapshot ? state.selected : retainSelection(events, state.selected) };
    }
    case 'select': return { ...state, selected: action.id };
    case 'toggle': return state.snapshot ? { ...state, snapshot: null, selected: retainSelection(state.events, state.selected) } : { ...state, snapshot: state.events };
    case 'clear': return { events: [], snapshot: state.snapshot ? [] : null, selected: null };
  }
}

type Connection = 'connecting' | 'live' | 'disconnected';

export function useInspector() {
  const [state, dispatch] = useReducer(reducer, initial);
  const [filters, setFilters] = useState(emptyFilters);
  const [connection, setConnection] = useState<Connection>('connecting');
  const [captureError, setCaptureError] = useState<string | null>(null);
  const [gap, setGap] = useState(false);
  const [purchaseMode, setPurchaseMode] = useState(false);
  const [attempt, setAttempt] = useState(0);
  useEffect(() => {
    const stream = new EventSource('/api/events');
    stream.onopen = () => setConnection('live');
    stream.onerror = () => { stream.close(); setConnection('disconnected'); };
    stream.addEventListener('observation', event => {
      try {
        const value: unknown = JSON.parse(event.data);
        if (isObservation(value)) dispatch({ type: 'receive', event: { observation: value } });
        else setGap(true);
      } catch { setGap(true); }
    });
    stream.addEventListener('purchase_observation', event => {
      try {
        const value: unknown = JSON.parse(event.data);
        if (isPurchaseObservation(value)) dispatch({ type: 'receive', event: value });
        else setGap(true);
      } catch { setGap(true); }
    });
    stream.addEventListener('purchase_mode', event => {
      try {
        const value: unknown = JSON.parse(event.data);
        if (record(value) && Object.keys(value).length === 0) setPurchaseMode(true);
        else setGap(true);
      } catch { setGap(true); }
    });
    stream.addEventListener('gap', () => setGap(true));
    stream.addEventListener('capture_status', event => {
      try {
        const value: unknown = JSON.parse(event.data);
        if (!record(value)) return;
        if (value.state === 'running') setCaptureError(null);
        if (value.state === 'failed' && typeof value.reason === 'string') setCaptureError(value.reason);
      } catch { setGap(true); }
    });
    return () => stream.close();
  }, [attempt]);

  const events = state.snapshot ?? state.events;
  const query = filters.search.trim().toLowerCase();
  const visible = events.filter(({ observation }) =>
    (!filters.app || appName(observation) === filters.app) && (!filters.kind || observation.kind === filters.kind)
    && (!filters.source || observation.source === filters.source) && (!query || JSON.stringify(observation).toLowerCase().includes(query)));
  return {
    events, visible, connection, captureError, gap, purchaseMode, filters, setFilters,
    paused: state.snapshot !== null,
    selected: visible.find(({ observation }) => observation.event_id === state.selected),
    select: (id: string) => dispatch({ type: 'select', id }),
    togglePause: () => dispatch({ type: 'toggle' }),
    clear: () => dispatch({ type: 'clear' }),
    reconnect: () => { setConnection('connecting'); setGap(true); setPurchaseMode(false); setAttempt(value => value + 1); },
  };
}
