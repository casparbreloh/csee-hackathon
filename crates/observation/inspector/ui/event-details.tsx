import { useState } from 'react';
import { ActionIcon, Tabs } from '@mantine/core';
import { IconBraces, IconCheck, IconCopy } from '@tabler/icons-react';
import { appName, formatJson, formatTimestamp, payload, sourceLabel, type Observation } from './observation';

const panel = 'min-w-0 border-t border-line px-5 pb-5 lg:border-t-0 lg:border-l';

export function EventDetails({ event }: { event?: Observation }) {
  if (!event) return <aside aria-label="Event details" className={`${panel} flex min-h-36 flex-col items-center justify-center gap-2 text-sm text-muted`}><IconBraces size={26}/><p>Select an event</p></aside>;
  return <SelectedEvent key={event.event_id} event={event}/>;
}

function SelectedEvent({ event }: { event: Observation }) {
  const [copy, setCopy] = useState<'idle' | 'done' | 'error'>('idle');
  async function copyJson() {
    try { await navigator.clipboard.writeText(formatJson(event)); setCopy('done'); }
    catch { setCopy('error'); }
  }
  const metadata = [
    ['Observed', formatTimestamp(event.observed_at_ms)], ['Captured', formatTimestamp(event.captured_at_ms)],
    ['App', appName(event)], ['Source', sourceLabel], ['Sequence', event.sequence], ['Session', event.session_id],
  ];
  return <aside className={panel} aria-label="Event details">
    <div className="flex h-14 items-center justify-between"><h2 className="text-xs font-semibold">Event details</h2><ActionIcon aria-label="Copy event JSON" variant="subtle" color="gray" onClick={copyJson}>{copy === 'done' ? <IconCheck size={17}/> : <IconCopy size={17}/>}</ActionIcon></div>
    {copy === 'done' && <span className="sr-only" role="status">Copied event JSON</span>}
    {copy === 'error' && <p className="mb-2 text-xs text-red-800" role="alert">Copy unavailable. Select text in the JSON tab.</p>}
    <h3 className="mt-4 flex items-center gap-2 font-mono text-sm font-semibold [overflow-wrap:anywhere]"><span className="size-2 shrink-0 rounded-full bg-accent"/>{event.kind}</h3>
    <p className="mt-2 mb-5 pl-4 font-mono text-[11px] text-muted [overflow-wrap:anywhere]">{event.event_id}</p>
    <Tabs defaultValue="overview">
      <Tabs.List aria-label="Event representation"><Tabs.Tab value="overview">Overview</Tabs.Tab><Tabs.Tab value="json">JSON</Tabs.Tab></Tabs.List>
      <Tabs.Panel value="overview">
        <dl className="my-5 grid grid-cols-[65px_minmax(0,1fr)] gap-x-3 gap-y-3 text-xs">
          {metadata.map(([label, value]) => <DetailsField key={label} label={String(label)} value={value}/>)}</dl>
        <h4 className="mb-2 text-[10px] font-semibold tracking-widest text-muted">PAYLOAD</h4>
        <dl className="grid gap-2 rounded-md border border-line bg-surface p-3 font-mono text-xs">
          {payload(event).map(([label, value]) => <div key={label}><DetailsField label={label} value={value}/></div>)}
        </dl>
      </Tabs.Panel>
      <Tabs.Panel value="json"><pre className="max-h-110 overflow-auto py-4 font-mono text-[11px] whitespace-pre-wrap text-accent [overflow-wrap:anywhere]">{formatJson(event)}</pre></Tabs.Panel>
    </Tabs>
  </aside>;
}

function DetailsField({ label, value }: { label: string; value: string | number | null | undefined }) {
  return <><dt className="text-muted">{label}</dt><dd className="m-0 [overflow-wrap:anywhere]">{value ?? '—'}</dd></>;
}
