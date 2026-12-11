import { useEffect, useRef, useState } from 'react';
import { createRoot } from 'react-dom/client';
import { ActionIcon, Badge, Button, MantineProvider, Select, TextInput, createTheme } from '@mantine/core';
import { IconActivity, IconArrowDown, IconBraces, IconCheck, IconChevronRight, IconCircle, IconCopy, IconPlayerPause, IconPlayerPlay, IconSearch, IconTrash, IconX } from '@tabler/icons-react';
import { Agentation } from 'agentation';
import '@mantine/core/styles.css';
import './styles.css';
import '../dev-toolbar/embed.css';

const params = new URLSearchParams(location.search);
document.body.toggleAttribute('data-dev-preview', params.get('embed') === '1');
type Event = { id: string; timestamp: string; app: string; source: string; type: string; summary: string; window: string; payload: Record<string, unknown> };
const samples = [
  { app: 'Safari', source: 'Accessibility', type: 'window.focused', summary: 'Q3 planning — Product workspace', window: 'Product workspace', payload: { role: 'AXWindow', title: 'Q3 planning — Product workspace', url: 'https://workspace.example/q3-planning' } },
  { app: 'Safari', source: 'Accessibility', type: 'selection.changed', summary: 'Selected “Confirm the launch timeline”', window: 'Product workspace', payload: { role: 'AXStaticText', text: 'Confirm the launch timeline', selection_length: 27 } },
  { app: 'Notes', source: 'Accessibility', type: 'window.focused', summary: 'Launch sync — meeting notes', window: 'Launch sync', payload: { role: 'AXWindow', title: 'Launch sync — meeting notes' } },
  { app: 'Notes', source: 'Accessibility', type: 'text.changed', summary: 'Added “Follow up with design on Friday”', window: 'Launch sync', payload: { role: 'AXTextArea', text: 'Follow up with design on Friday', character_count: 34 } },
  { app: 'Safari', source: 'Screen capture', type: 'screen.captured', summary: 'Product workspace captured', window: 'Product workspace', payload: { width: 1440, height: 900, image: '[omitted in mockup]', capture_reason: 'window_changed' } },
  { app: 'Notes', source: 'Accessibility', type: 'element.focused', summary: 'Text area focused', window: 'Launch sync', payload: { role: 'AXTextArea', editable: true, focused: true } },
];
function makeEvent(index: number, time: number): Event {
  return { ...samples[index % samples.length]!, id: `evt_${String(index + 1).padStart(6, '0')}`, timestamp: new Date(time).toISOString() };
}
const start = Date.now();
const initial = Array.from({ length: 28 }, (_, index) => makeEvent(index, start - (27 - index) * 1700)).reverse();
const time = (event: Event) => event.timestamp.slice(11, 23);

function EventFilters({ search, setSearch, app, setApp, type, setType, source, setSource }: { search: string; setSearch(v: string): void; app: string | null; setApp(v: string | null): void; type: string | null; setType(v: string | null): void; source: string | null; setSource(v: string | null): void }) {
  return <section className="filters" aria-label="Event filters" data-element="event-filters">
    <TextInput className="search" aria-label="Search events" placeholder="Search events…" leftSection={<IconSearch size={16}/>} value={search} onChange={event => setSearch(event.currentTarget.value)}/>
    <Select aria-label="Filter by app" placeholder="All apps" data={['Safari', 'Notes']} value={app} onChange={setApp} clearable/>
    <Select aria-label="Filter by event type" placeholder="All event types" data={[...new Set(samples.map(event => event.type))]} value={type} onChange={setType} clearable/>
    <Select aria-label="Filter by source" placeholder="All sources" data={['Accessibility', 'Screen capture']} value={source} onChange={setSource} clearable/>
    {(search || app || type || source) && <ActionIcon aria-label="Reset filters" variant="subtle" color="gray" onClick={() => { setSearch(''); setApp(null); setType(null); setSource(null); }}><IconX size={16}/></ActionIcon>}
  </section>;
}
function EventDetails({ event }: { event: Event | undefined }) {
  const [tab, setTab] = useState('fields');
  const [copied, setCopied] = useState(false);
  const [copyError, setCopyError] = useState(false);
  useEffect(() => { setCopied(false); setCopyError(false); }, [event?.id]);
  useEffect(() => { if (!copied) return; const timer = setTimeout(() => setCopied(false), 1800); return () => clearTimeout(timer); }, [copied]);
  if (!event) return <aside className="details vacant"><IconBraces size={26}/><p>Select an event</p></aside>;
  async function copy() {
    try { await navigator.clipboard.writeText(JSON.stringify(event, null, 2)); setCopied(true); setCopyError(false); }
    catch { setCopyError(true); }
  }
  return <aside className="details" data-element="event-details">
    <div className="detail-top"><h2>Event details</h2><ActionIcon aria-label={copied ? 'Copied' : 'Copy event JSON'} variant="subtle" color="gray" onClick={copy}>{copied ? <IconCheck size={17}/> : <IconCopy size={17}/>}</ActionIcon></div>
    {copyError && <p role="alert" className="copy-error">Copy unavailable. Select text in the JSON tab.</p>}
    <div className="detail-title"><span className={`event-dot ${event.app.toLowerCase()}`}/><h3>{event.type}</h3></div>
    <p className="event-id">{event.id}</p>
    <div className="detail-tabs" role="tablist" aria-label="Event representation">{['fields', 'json'].map(item => <button key={item} role="tab" id={`tab-${item}`} aria-controls="event-panel" aria-selected={tab === item} onClick={() => setTab(item)}>{item === 'fields' ? 'Overview' : 'JSON'}</button>)}</div>
    <div id="event-panel" role="tabpanel" aria-labelledby={`tab-${tab}`}>
      {tab === 'json' ? <pre className="json">{JSON.stringify(event, null, 2)}</pre> : <>
        <dl className="metadata"><dt>Timestamp</dt><dd className="mono">{event.timestamp.replace('T', ' ').replace('Z', ' UTC')}</dd><dt>App</dt><dd>{event.app}</dd><dt>Source</dt><dd>{event.source}</dd><dt>Window</dt><dd>{event.window}</dd></dl>
        <h4>PAYLOAD</h4><div className="payload">{Object.entries(event.payload).map(([key, value]) => <div key={key}><span className="payload-key">{key}</span><span className={typeof value === 'string' ? 'string-value' : 'literal-value'}>{String(value)}</span></div>)}</div>
      </>}
    </div>
  </aside>;
}
function Inspector() {
  const [mode, setMode] = useState(params.get('state') ?? 'normal');
  const [events, setEvents] = useState<Event[]>(mode === 'empty' ? [] : initial);
  const [paused, setPaused] = useState(mode === 'empty');
  const [search, setSearch] = useState('');
  const [app, setApp] = useState<string | null>(null);
  const [type, setType] = useState<string | null>(null);
  const [source, setSource] = useState<string | null>(null);
  const [selected, setSelected] = useState(initial[3]!.id);
  const next = useRef(28);
  useEffect(() => {
    if (paused || mode === 'error') return;
    const timer = setInterval(() => { const event = makeEvent(next.current++, Date.now()); setEvents(previous => [event, ...previous].slice(0, 250)); }, 2200);
    return () => clearInterval(timer);
  }, [paused, mode]);
  const visible = events.filter(event => (!app || event.app === app) && (!type || event.type === type) && (!source || event.source === source) && JSON.stringify(event).toLowerCase().includes(search.toLowerCase()));
  const active = visible.find(event => event.id === selected);
  const disconnected = mode === 'error';
  return <main className="inspector">
    <header className="app-header"><div className="brand"><div className="brand-mark"><IconActivity size={21}/></div><strong>carry</strong><span className="header-slash">/</span><span>observation</span></div><Badge variant="outline" color="gray" size="sm">MOCK DATA</Badge></header>
    <section className="page-heading"><div><div className="eyebrow">DEVELOPER TOOLS</div><h1>Event inspector</h1></div><div className="stream-status"><span className={`status-dot ${disconnected ? 'offline' : paused ? 'paused' : ''}`}/>{disconnected ? 'Disconnected' : paused ? 'Paused' : 'Live stream'}<span className="local-address">localhost</span></div></section>
    <EventFilters {...{ search, setSearch, app, setApp, type, setType, source, setSource }}/>
    {disconnected && <div className="connection-error" role="alert"><span>Stream disconnected. Buffered events are still available.</span><Button variant="subtle" size="xs" color="red" onClick={() => { setMode('normal'); setPaused(false); }}>Reconnect</Button></div>}
    <section className="workspace">
      <div className="event-list"><div className="list-toolbar"><div><strong>Events</strong><span>{visible.length}{visible.length !== events.length ? ` / ${events.length}` : ''}</span></div><div className="list-actions"><span className="buffer-label">250 event buffer</span><ActionIcon variant="subtle" color="gray" aria-label={paused ? 'Resume stream' : 'Pause stream'} disabled={disconnected} onClick={() => setPaused(!paused)}>{paused ? <IconPlayerPlay size={17}/> : <IconPlayerPause size={17}/>}</ActionIcon><ActionIcon variant="subtle" color="gray" aria-label="Clear events" onClick={() => setEvents([])}><IconTrash size={17}/></ActionIcon></div></div>
        <div className="table-scroll"><table><thead><tr><th>TIME <IconArrowDown size={11}/></th><th>APP</th><th>EVENT</th><th>SUMMARY</th><th><span className="sr-only">Details</span></th></tr></thead><tbody>{visible.map(event => <tr key={event.id} data-selected={active?.id === event.id}><td className="time mono">{time(event)}</td><td><span className={`app-symbol ${event.app.toLowerCase()}`}>{event.app.slice(0, 1)}</span>{event.app}</td><td><button className="event-select mono" aria-label={`Inspect ${event.id}: ${event.type}`} aria-pressed={active?.id === event.id} onClick={() => setSelected(event.id)}>{event.type}</button></td><td className="summary" onClick={() => setSelected(event.id)}>{event.summary}</td><td><IconChevronRight size={14}/></td></tr>)}</tbody></table>
        {!visible.length && <div className="empty"><IconCircle size={28}/><h3>{events.length ? 'No matching events' : 'No events yet'}</h3><p>{events.length ? 'Adjust your filters to see more events.' : paused ? 'Resume the stream to receive events.' : 'Waiting for the next event…'}</p></div>}</div>
        <footer><span>Newest first</span><span>All timestamps UTC</span></footer>
      </div>
      <EventDetails event={active}/>
    </section>
  </main>;
}
const theme = createTheme({ primaryColor: 'blue', defaultRadius: 'md', fontFamily: '-apple-system, BlinkMacSystemFont, "Segoe UI", sans-serif', fontSizes: { sm: '13px' }, colors: { blue: ['#edf2ff','#dce6fc','#b9cff9','#94b6f7','#719ff4','#588ff2','#4986f2','#3973d8','#2e66c1','#2056aa'] } });
createRoot(document.getElementById('root')!).render(<MantineProvider theme={theme}><Inspector/>{import.meta.env.DEV && <Agentation className="mockup-annotation-toolbar"/>}</MantineProvider>);
