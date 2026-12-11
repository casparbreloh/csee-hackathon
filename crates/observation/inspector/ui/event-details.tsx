import { useState } from 'react';
import { ActionIcon, Tabs, UnstyledButton } from '@mantine/core';
import { IconBraces, IconCheck, IconCopy } from '@tabler/icons-react';
import { appName, formatJson, formatTimestamp, payload, sourceLabel, type BufferedEvent, type Observation, type PurchaseDiagnostic } from './observation';
import { PurchaseBadge } from './purchase-badge';

const panel = 'min-w-0 border-t border-line px-5 pb-5 lg:border-t-0 lg:border-l';

type EvidenceNavigation = { buffered: ReadonlyMap<string, Observation>; onFollow(id: string): void };

export function EventDetails({ item, ...navigation }: EvidenceNavigation & { item?: BufferedEvent }) {
  if (!item) return <aside aria-label="Event details" className={`${panel} flex min-h-36 flex-col items-center justify-center gap-2 text-sm text-muted`}><IconBraces size={26}/><p>Select an event</p></aside>;
  return <SelectedEvent key={item.observation.event_id} item={item} {...navigation}/>;
}

function SelectedEvent({ item: { observation: event, diagnostic }, ...navigation }: EvidenceNavigation & { item: BufferedEvent }) {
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
        {diagnostic && <PurchaseDetails diagnostic={diagnostic} {...navigation}/>}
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

function evidenceLabel(event?: Observation) {
  if (!event) return 'No longer in the timeline';
  if (event.kind === 'selection_changed') {
    if (event.app.bundle_id === 'com.apple.finder') return 'Finder selection';
    if (event.app.bundle_id === 'com.apple.Numbers' || event.app.bundle_id === 'com.apple.iWork.Numbers') return 'Numbers request';
  }
  return appName(event) ?? 'Observation';
}

function PurchaseDetails({ diagnostic, buffered, onFollow }: EvidenceNavigation & { diagnostic: PurchaseDiagnostic }) {
  return <section className="my-4 grid gap-2 rounded-md border border-line bg-surface p-3 text-xs" aria-label="Purchase diagnostic">
    <h4 className="text-[10px] font-semibold tracking-widest text-muted">PURCHASE DIAGNOSTIC</h4>
    <div><PurchaseBadge diagnostic={diagnostic}/></div>
    <div>
      <p className="text-muted">Evidence events</p>
      {diagnostic.evidence_event_ids.length ? <ul className="mt-1 grid list-none gap-2 p-0">
        {diagnostic.evidence_event_ids.map((id, index) => {
          const event = buffered.get(id);
          return <li key={`${index}:${id}`}>
            <p>{evidenceLabel(event)}</p>
            {event
              ? <UnstyledButton type="button" className="rounded text-xs text-accent underline underline-offset-2 focus-visible:outline-2 focus-visible:outline-offset-2" onClick={() => onFollow(id)}><code className="break-all">{id}</code></UnstyledButton>
              : <code className="break-all text-muted">{id}</code>}
          </li>;
        })}
      </ul> : <p>None</p>}
    </div>
  </section>;
}

function DetailsField({ label, value }: { label: string; value: string | number | null | undefined }) {
  return <><dt className="text-muted">{label}</dt><dd className="m-0 [overflow-wrap:anywhere]">{value ?? '—'}</dd></>;
}
