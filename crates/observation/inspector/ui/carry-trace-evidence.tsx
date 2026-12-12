import { useState } from 'react';
import { Button, Modal, TextInput } from '@mantine/core';
import { formatTimestamp } from './observation';
import { inputApp, inputPayload, inputSummary, type InputObservation } from './carry-trace-observation';
import type { TraceInputs } from './carry-trace-data';

export function EvidenceList({ ids, inputs, onEvidence }: { ids: string[]; inputs?: TraceInputs; onEvidence(id: string): void }) {
  if (!ids.length) return null;
  return <section className="carry-evidence" aria-label="Evidence IDs">
    <h4>Evidence IDs</h4>
    <ul>{ids.map(id => <li key={id}>
      {inputs?.observations.has(id)
        ? <button className="carry-evidence-link" type="button" aria-label={`Inspect evidence ${id}`} onClick={() => onEvidence(id)}><code>{id}</code></button>
        : <code>{id}</code>}
    </li>)}</ul>
  </section>;
}

export function ObservationDetails({ item, onClose }: { item?: InputObservation; onClose(): void }) {
  return <Modal title="Evidence observation" opened={!!item} onClose={onClose} centered>
    {item && <>
      <p className="break-all font-mono text-xs text-muted">{item.event_id}</p>
      <dl className="carry-fields">
        {[['App', inputApp(item)], ['Event', item.kind], ['Observed', formatTimestamp(item.observed_at_ms)], ...inputPayload(item)].map(([key, value]) => (
          <div className="carry-field" key={key}><dt>{key}</dt><dd>{value ?? '—'}</dd></div>
        ))}
      </dl>
    </>}
  </Modal>;
}

export function BrowseTraceInputs({ inputs, onClose, onEvidence }: { inputs: TraceInputs; onClose(): void; onEvidence(id: string): void }) {
  const [query, setQuery] = useState('');
  const search = query.trim().toLowerCase();
  const matches = [...inputs.observations.values()].filter(item => [inputApp(item), item.kind, item.event_id, inputSummary(item)].join(' ').toLowerCase().includes(search));
  return <Modal title={`Observations in ${inputs.filename}`} opened onClose={onClose} centered>
    <TextInput label="Search input observations" value={query} onChange={event => setQuery(event.currentTarget.value)}/>
    {matches.length === 0 && <p className="mt-3 text-sm text-muted">No matching observations.</p>}
    {matches.length > 100 && <p className="mt-3 text-xs text-muted">Showing the first 100 of {matches.length}. Search to narrow the list.</p>}
    <div className="mt-2 grid max-h-80 gap-1 overflow-auto">
      {matches.slice(0, 100).map(item => <Button key={item.event_id} size="xs" color="gray" variant="subtle" justify="start" onClick={() => onEvidence(item.event_id)}>
        {inputApp(item) ?? 'Capture'} {item.kind} ({item.event_id})
      </Button>)}
    </div>
  </Modal>;
}
