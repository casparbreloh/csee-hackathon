import { createRoot } from 'react-dom/client';
import { Badge, Button, MantineProvider, createTheme } from '@mantine/core';
import { IconActivity } from '@tabler/icons-react';
import { EventList } from './event-list';
import { EventFilters } from './event-filters';
import { EventDetails } from './event-details';
import { appName } from './observation';
import { useInspector } from './use-inspector';
import './styles.css';

function Inspector() {
  const state = useInspector();
  const apps = state.events.flatMap(event => { const name = appName(event); return name ? [name] : []; });
  const kinds = state.events.map(event => event.kind);
  return <>
    <a className="sr-only focus:not-sr-only" href="#inspector">Skip to event inspector</a>
    <main id="inspector" className="mx-auto min-h-screen max-w-450 px-4 pb-8 text-ink lg:px-9">
      <header className="flex h-16 items-center justify-between border-b border-line">
        <div className="flex items-center gap-3 text-sm text-muted"><span className="grid size-8 place-items-center rounded-lg bg-ink text-white"><IconActivity size={21}/></span><strong className="text-xl tracking-tight text-ink">carry</strong><span aria-hidden>/</span><span>observation</span></div>
        <Badge variant="outline" color="gray" size="sm">LOCAL CAPTURE</Badge>
      </header>
      <div className="flex flex-wrap items-center justify-between gap-3 pt-7 pb-6">
        <div><p className="mb-1 text-[10px] font-semibold tracking-widest text-muted">DEVELOPER TOOLS</p><h1 className="text-2xl font-semibold tracking-tight lg:text-[27px]">Event inspector</h1></div>
        <StreamStatus connection={state.connection} paused={state.paused} failed={state.captureError !== null}/>
      </div>
      <EventFilters filters={state.filters} apps={apps} kinds={kinds} onChange={state.setFilters}/>
      {state.connection === 'disconnected' && <div role="alert" className="mb-4 flex items-center justify-between gap-2 rounded-md border border-red-200 bg-red-50 px-3 py-1 text-xs text-red-800"><span>Stream disconnected. Buffered events are still available.</span><Button variant="subtle" size="xs" color="red" onClick={state.reconnect}>Reconnect</Button></div>}
      {state.captureError !== null && <div role="alert" className="mb-4 rounded-md border border-red-200 bg-red-50 px-3 py-2 text-xs text-red-800"><strong>Capture stopped. </strong><span>{state.captureError}</span><span> Restart the inspector to resume capture.</span></div>}
      {state.gap && <p role="status" className="mb-4 rounded-md border border-amber-200 bg-amber-50 px-3 py-2 text-xs text-amber-900">Some events may be missing.</p>}
      <div className="grid min-h-100 overflow-hidden rounded-lg border border-line bg-white shadow-xs lg:grid-cols-[minmax(0,1fr)_340px]">
        <EventList visible={state.visible} total={state.events.length} selected={state.selected?.event_id} paused={state.paused} onSelect={state.select} onToggle={state.togglePause} onClear={state.clear}/>
        <EventDetails event={state.selected}/>
      </div>
    </main>
  </>;
}

function StreamStatus({ connection, paused, failed }: { connection: 'live' | 'connecting' | 'disconnected'; paused: boolean; failed: boolean }) {
  const [label, dot] = connection === 'disconnected' ? ['Disconnected', 'bg-red-600']
    : failed ? ['Capture stopped', 'bg-red-600'] : connection === 'connecting' ? ['Connecting…', 'bg-slate-400']
    : paused ? ['Paused', 'bg-amber-600'] : ['Live stream', 'bg-emerald-600'];
  return <div className="flex items-center gap-2 text-xs text-muted" role="status"><span className={`size-2 rounded-full ${dot}`}/><span>{label}</span><span className="ml-1 border-l border-line pl-3 font-mono text-[11px]">loopback</span></div>;
}

const theme = createTheme({ primaryColor: 'blue', defaultRadius: 'md', fontFamily: '-apple-system, BlinkMacSystemFont, "Segoe UI", sans-serif', fontSizes: { sm: '13px' } });
createRoot(document.getElementById('root')!).render(<MantineProvider theme={theme} forceColorScheme="light"><Inspector/></MantineProvider>);
