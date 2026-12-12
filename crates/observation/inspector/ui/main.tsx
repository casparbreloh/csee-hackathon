import { useMemo, useState } from 'react';
import { createRoot } from 'react-dom/client';
import { Badge, Button, MantineProvider, Tabs, createTheme } from '@mantine/core';
import { CarryTrace } from './carry-trace';
import { useInspectorMode } from './use-carry-trace';
import { EventList } from './event-list';
import { EventFilters } from './event-filters';
import { EventDetails } from './event-details';
import { RecordingControls } from './recording-controls';
import { appName } from './observation';
import { emptyFilters, useInspector } from './use-inspector';
import { WorkflowTimeline } from './workflow-timeline';
import './styles.css';

function ObservationInspector({ state }: { state: ReturnType<typeof useInspector> }) {
  const [focusRequest, setFocusRequest] = useState<{ id: string } | null>(null);
  const apps = state.events.flatMap(({ observation }) => { const name = appName(observation); return name ? [name] : []; });
  const kinds = state.events.map(({ observation }) => observation.kind);
  const buffered = new Map(state.events.map(({ observation }) => [observation.event_id, observation]));
  function followEvidence(id: string) {
    if (!buffered.has(id)) return;
    if (!state.visible.some(({ observation }) => observation.event_id === id)) state.setFilters(emptyFilters);
    state.select(id);
    setFocusRequest({ id });
  }
  return <section aria-label="Observation events">
      <div className="flex flex-wrap items-center justify-between gap-x-6 gap-y-2 pt-4 pb-3">
        <RecordingControls recording={state.recording} available={state.recordingAvailable} purchaseMode={state.purchaseMode}
          onRecord={state.startRecording} onStop={state.stopRecording} onDownload={state.downloadRecording}/>
        <div className="flex flex-wrap items-center gap-3">
          {state.purchaseMode && <Badge variant="light" color="gray" size="sm" tt="none">Purchase mode</Badge>}
          <StreamStatus connection={state.connection} paused={state.paused} failed={state.captureError !== null}/>
        </div>
      </div>
      <EventFilters filters={state.filters} apps={apps} kinds={kinds} onChange={state.setFilters}/>
      {state.connection === 'disconnected' && <div role="alert" className="mb-4 flex items-center justify-between gap-2 rounded-md border border-red-200 bg-red-50 px-3 py-1 text-xs text-red-800"><span>Stream disconnected. Buffered events are still available.</span><Button variant="subtle" size="xs" color="red" onClick={state.reconnect}>Reconnect</Button></div>}
      {state.captureError !== null && <div role="alert" className="mb-4 rounded-md border border-red-200 bg-red-50 px-3 py-2 text-xs text-red-800"><strong>Capture stopped. </strong><span>{state.captureError}</span><span> Restart the inspector to resume capture.</span></div>}
      {state.gap && <p role="status" className="mb-4 rounded-md border border-amber-200 bg-amber-50 px-3 py-2 text-xs text-amber-900">Some events may be missing.</p>}
      <div className={state.workflow ? 'grid items-start gap-4 min-[900px]:grid-cols-[minmax(0,1fr)_minmax(280px,0.42fr)]' : undefined}>
        <div className={`grid min-h-100 min-w-0 overflow-hidden rounded-lg border border-line bg-white shadow-xs ${state.workflow ? '2xl:grid-cols-[minmax(0,1fr)_250px]' : 'lg:grid-cols-[minmax(0,1fr)_340px]'}`}>
          <EventList signalReplay={state.signalReplay} visible={state.visible} total={state.events.length} selected={state.selected?.observation.event_id} paused={state.paused} focusRequest={focusRequest} onSelect={state.select} onToggle={state.togglePause} onClear={state.clear}/>
          <EventDetails item={state.selected} buffered={buffered} onFollow={followEvidence}/>
        </div>
        {state.workflow && <div className="row-start-1 min-[900px]:col-start-2"><WorkflowTimeline progress={state.workflow} buffered={new Set(buffered.keys())} onFollow={followEvidence}/></div>}
      </div>
  </section>;
}

function Inspector() {
  const mode = useInspectorMode();
  const [selectedTab, selectTab] = useState<string | null>(null);
  const activeTab = selectedTab ?? (mode && mode.mode !== 'events' ? 'trace' : 'events');
  const eventsAvailable = !!mode && mode.mode !== 'saved-trace';
  const state = useInspector(eventsAvailable);
  const observations = useMemo(() => new Map(state.events.map(({ observation }) => [observation.event_id, observation])), [state.events]);
  return <>
    <a className="sr-only focus:not-sr-only" href="#inspector">Skip to event inspector</a>
    <main id="inspector" data-trace-active={activeTab === 'trace'} className="inspector-shell mx-auto max-w-450 px-4 pt-4 pb-8 text-ink lg:px-9">
      <h1 className="mb-2 shrink-0 text-xl font-semibold">Inspector</h1>
      {mode && <Tabs className="inspector-views" value={activeTab} onChange={selectTab}>
        <Tabs.List className="shrink-0" aria-label="Inspector views">
          <Tabs.Tab value="events">Events</Tabs.Tab><Tabs.Tab value="trace">Carry Trace</Tabs.Tab>
        </Tabs.List>
        <Tabs.Panel value="events">
          {eventsAvailable ? <ObservationInspector state={state}/> : <p className="mt-4 rounded-md border border-line bg-white p-3 text-sm">Observation capture is not available in this Inspector session.</p>}
        </Tabs.Panel>
        <Tabs.Panel value="trace" className="inspector-trace-panel"><CarryTrace mode={mode} liveObservations={observations}/></Tabs.Panel>
      </Tabs>}
    </main>
  </>;
}

function StreamStatus({ connection, paused, failed }: { connection: 'live' | 'connecting' | 'disconnected'; paused: boolean; failed: boolean }) {
  const [label, dot] = connection === 'disconnected' ? ['Disconnected', 'bg-red-600']
    : failed ? ['Capture stopped', 'bg-red-600'] : connection === 'connecting' ? ['Connecting…', 'bg-slate-400']
    : paused ? ['Paused', 'bg-amber-600'] : ['Live stream', 'bg-emerald-600'];
  return <div className="flex items-center gap-2 text-xs text-muted" role="status"><span className={`size-2 rounded-full ${dot}`}/><span>{label}</span></div>;
}

const theme = createTheme({ primaryColor: 'blue', defaultRadius: 'md', fontFamily: '-apple-system, BlinkMacSystemFont, "Segoe UI", sans-serif', fontSizes: { sm: '13px' } });
createRoot(document.getElementById('root')!).render(<MantineProvider theme={theme} forceColorScheme="light"><Inspector/></MantineProvider>);
