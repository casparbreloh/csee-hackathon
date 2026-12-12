import { useEffect, useReducer, useState } from 'react';
import { appName, isObservation, isPurchaseObservation, record, type BufferedEvent } from './observation';
import { downloadRecording, isReplayContext, SessionRecording, type ReplayContext } from './recording';

import { isWorkflowProgress, type WorkflowProgress } from './workflow-progress';

export const capacity = 250;
export type Filters = { search: string; app: string | null; kind: string | null; source: string | null };
export const emptyFilters: Filters = { search: '', app: null, kind: null, source: null };
type State = { events: BufferedEvent[]; snapshot: BufferedEvent[] | null; selected: string | null; workflow: WorkflowProgress | null; workflowSnapshot: WorkflowProgress | null };
type Action = { type: 'receive'; event: BufferedEvent; workflow?: WorkflowProgress } | { type: 'select'; id: string } | { type: 'toggle' } | { type: 'clear' }
  | { type: 'connect'; workflow: WorkflowProgress | null } | { type: 'workflow'; workflow: WorkflowProgress };
const initial: State = { events: [], snapshot: null, selected: null, workflow: null, workflowSnapshot: null };

function retainSelection(events: BufferedEvent[], selected: string | null) {
  return events.some(({ observation }) => observation.event_id === selected) ? selected : null;
}
function reducer(state: State, action: Action): State {
  switch (action.type) {
    case 'receive': {
      const events = [action.event, ...state.events].slice(0, capacity);
      return { ...state, events, workflow: action.workflow ?? state.workflow, selected: state.snapshot ? state.selected : retainSelection(events, state.selected) };
    }
    case 'select': return { ...state, selected: action.id };
    case 'toggle': return state.snapshot ? { ...state, snapshot: null, workflowSnapshot: null, selected: retainSelection(state.events, state.selected) } : { ...state, snapshot: state.events, workflowSnapshot: state.workflow };
    case 'clear': return { ...state, events: [], snapshot: state.snapshot ? [] : null, selected: null };
    case 'connect': return { ...state, workflow: action.workflow, workflowSnapshot: action.workflow };
    case 'workflow': return { ...state, workflow: action.workflow };
  }
}

type Connection = 'connecting' | 'live' | 'disconnected';

export function useInspector(enabled: boolean) {
  const [state, dispatch] = useReducer(reducer, initial);
  const [filters, setFilters] = useState(emptyFilters);
  const [connection, setConnection] = useState<Connection>('connecting');
  const [captureError, setCaptureError] = useState<string | null>(null);
  const [gap, setGap] = useState(false);
  const [purchaseMode, setPurchaseMode] = useState(false);
  const [signalReplay, setSignalReplay] = useState(false);
  const [attempt, setAttempt] = useState(0);
  const [recorder] = useState(() => new SessionRecording());
  const [recording, setRecording] = useState(recorder.status);
  const [recordingAvailable, setRecordingAvailable] = useState(false);
  useEffect(() => {
    if (!enabled) return;
    const stream = new EventSource('/api/events');
    function syncRecorder() {
      setRecording(recorder.status);
      setRecordingAvailable(recorder.available);
    }
    function interrupt(reason: string) {
      recorder.interrupt(reason);
      syncRecorder();
    }
    function reportGap() {
      setGap(true);
      interrupt('Events were missed.');
    }
    function receive(event: BufferedEvent, context: ReplayContext | null, workflow?: WorkflowProgress) {
      if (!recorder.receive(event.observation, context)) setGap(true);
      syncRecorder();
      dispatch({ type: 'receive', event, workflow });
    }
    stream.onerror = () => {
      stream.close();
      interrupt('Stream disconnected.');
      setConnection('disconnected');
    };
    stream.addEventListener('observation', event => {
      try {
        const value: unknown = JSON.parse(event.data);
        if (isObservation(value)) receive({ observation: value }, null);
        else reportGap();
      } catch { reportGap(); }
    });
    stream.addEventListener('purchase_observation', event => {
      try {
        const value: unknown = JSON.parse(event.data);
        if (!isPurchaseObservation(value)) { reportGap(); return; }
        const { observation, diagnostic, replay_context, workflow_progress } = value;
        if (!isWorkflowProgress(workflow_progress)) { reportGap(); return; }
        receive({ observation, diagnostic: diagnostic ?? undefined }, isReplayContext(replay_context) ? replay_context : null, workflow_progress);
      } catch { reportGap(); }
    });
    stream.addEventListener('workflow_progress', event => {
      try {
        const value: unknown = JSON.parse(event.data);
        if (!isWorkflowProgress(value)) { reportGap(); return; }
        dispatch({ type: 'workflow', workflow: value });
      } catch { reportGap(); }
    });
    stream.addEventListener('gap', reportGap);
    stream.addEventListener('capture_status', event => {
      try {
        const value: unknown = JSON.parse(event.data);
        if (!record(value)) { reportGap(); return; }
        if (typeof value.purchase_mode === 'boolean') {
          const replay = value.signal_replay === true;
          setSignalReplay(replay);
          setPurchaseMode(value.purchase_mode);
          dispatch({ type: 'connect', workflow: isWorkflowProgress(value.workflow_progress) ? value.workflow_progress : null });
          const context = value.replay_context;
          const profiles = value.replay_profiles;
          if (replay) interrupt('Named-signal replay does not contain capture events.');
          else if (!value.purchase_mode) {
            recorder.connect(null, null);
            syncRecorder();
          } else if (isReplayContext(context) && record(profiles)) {
            recorder.connect(context, profiles);
            syncRecorder();
          } else reportGap();
          setConnection('live');
        }
        if (value.state === 'running') setCaptureError(null);
        if (value.state === 'failed' && typeof value.reason === 'string') {
          interrupt('Capture stopped.');
          setCaptureError(value.reason);
        }
      } catch { reportGap(); }
    });
    return () => stream.close();
  }, [attempt, enabled, recorder]);

  const events = state.snapshot ?? state.events;
  const query = filters.search.trim().toLowerCase();
  const visible = events.filter(({ observation }) =>
    (!filters.app || appName(observation) === filters.app) && (!filters.kind || observation.kind === filters.kind)
    && (!filters.source || observation.source === filters.source) && (!query || JSON.stringify(observation).toLowerCase().includes(query)));
  return {
    events, visible, connection, captureError, gap, purchaseMode, signalReplay, filters, setFilters,
    workflow: state.snapshot ? state.workflowSnapshot : state.workflow,
    recording, recordingAvailable: connection === 'live' && captureError === null && recordingAvailable,
    startRecording: () => { recorder.start(); setRecording(recorder.status); },
    stopRecording: () => { recorder.stop(); setRecording(recorder.status); },
    downloadRecording: () => {
      const lines = recorder.exportLines();
      if (lines) downloadRecording(lines);
    },
    paused: state.snapshot !== null,
    selected: visible.find(({ observation }) => observation.event_id === state.selected),
    select: (id: string) => dispatch({ type: 'select', id }),
    togglePause: () => dispatch({ type: 'toggle' }),
    clear: () => dispatch({ type: 'clear' }),
    reconnect: () => { setConnection('connecting'); setGap(true); setPurchaseMode(false); setAttempt(value => value + 1); },
  };
}
