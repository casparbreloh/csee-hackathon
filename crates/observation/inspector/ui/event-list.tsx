import { useLayoutEffect, useRef } from 'react';
import { ActionIcon } from '@mantine/core';
import { IconArrowDown, IconChevronRight, IconCircle, IconPlayerPause, IconPlayerPlay, IconTrash } from '@tabler/icons-react';
import { appName, formatTimestamp, summary, type BufferedEvent } from './observation';
import { PurchaseBadge } from './purchase-badge';

export function EventList({ visible, total, selected, paused, focusRequest, onSelect, onToggle, onClear, signalReplay }: {
  signalReplay: boolean;
  visible: BufferedEvent[]; total: number; selected?: string; paused: boolean; focusRequest: { id: string } | null;
  onSelect(id: string): void; onToggle(): void; onClear(): void;
}) {
  const table = useRef<HTMLTableElement>(null);
  useLayoutEffect(() => {
    if (!focusRequest) return;
    const target = table.current?.querySelector<HTMLButtonElement>(`button[data-event-id="${CSS.escape(focusRequest.id)}"]`);
    target?.scrollIntoView({ block: 'nearest', inline: 'nearest' });
    target?.focus({ preventScroll: true });
  }, [focusRequest]);
  return <section className="flex min-w-0 flex-col" aria-label="Events">
    <div className="flex h-14 items-center justify-between border-b border-line px-4 text-xs">
      <div className="flex items-center gap-2.5"><strong>Events</strong><span className="rounded bg-surface px-1.5 py-0.5 text-muted">{visible.length}{visible.length !== total ? ` / ${total}` : ''}</span></div>
      <div className="flex items-center gap-2"><span className="mr-1 hidden text-[11px] text-muted lg:block">250 event buffer</span>
        <ActionIcon variant="subtle" color="gray" aria-label={paused ? 'Resume stream' : 'Pause stream'} onClick={onToggle}>{paused ? <IconPlayerPlay size={17}/> : <IconPlayerPause size={17}/>}</ActionIcon>
        <ActionIcon variant="subtle" color="gray" aria-label="Clear events" onClick={onClear}><IconTrash size={17}/></ActionIcon>
      </div>
    </div>
    <div className="min-h-65 max-h-[55vh] flex-1 overflow-auto lg:min-h-97">
      <table ref={table} className="w-full whitespace-nowrap text-left text-xs">
        <thead className="sticky top-0 z-10 bg-surface text-[10px] tracking-wide text-muted"><tr>
          <th className="h-9 border-b border-line pl-4" scope="col">TIME <IconArrowDown size={11} className="inline"/></th>
          <th className="border-b border-line px-3" scope="col">APP</th><th className="border-b border-line px-3" scope="col">EVENT</th>
          <th className="hidden border-b border-line px-3 xl:table-cell" scope="col">SUMMARY</th><th className="border-b border-line px-3" scope="col"><span className="sr-only">Details</span></th>
        </tr></thead>
        <tbody>{visible.map(({ observation: event, diagnostic }) => {
          const active = selected === event.event_id;
          const name = appName(event);
          return <tr key={event.event_id} onClick={() => onSelect(event.event_id)} className={`h-10 cursor-pointer border-b border-line ${active ? 'bg-selected' : 'hover:bg-surface'}`}>
            <td className={`pl-4 font-mono text-[11px] text-muted ${active ? 'shadow-[inset_3px_0_var(--color-accent)]' : ''}`}>{formatTimestamp(event.observed_at_ms).slice(11, 23)}</td>
            <td className="px-3">{name && <span className="mr-2 inline-grid size-5 place-items-center rounded bg-selected text-[10px] font-semibold text-accent" aria-hidden>{name.slice(0, 1)}</span>}{name ?? '—'}</td>
            <td className="px-3"><button className="cursor-pointer scroll-mt-9 rounded py-2 font-mono text-[11px] text-accent focus-visible:outline-2 focus-visible:outline-offset-2" type="button" data-event-id={event.event_id} aria-label={`Inspect ${event.event_id}`} aria-pressed={active} onClick={click => { click.stopPropagation(); onSelect(event.event_id); }}>{event.kind}</button>{diagnostic && <span className="ml-2 inline-flex align-middle"><PurchaseBadge diagnostic={diagnostic}/></span>}</td>
            <td className="hidden max-w-60 truncate px-3 text-muted xl:table-cell">{summary(event)}</td><td className="pr-4 text-muted"><IconChevronRight size={14}/></td>
          </tr>;
        })}</tbody>
      </table>
      {!visible.length && <div className="flex min-h-55 flex-col items-center justify-center gap-2 px-4 text-center text-muted">
        <IconCircle size={26}/><h3 className="text-sm font-medium text-ink">{total ? 'No matching events' : 'No events yet'}</h3>
        <p className="text-xs">{signalReplay ? 'Named-signal replay has no capture events.' : total ? 'Adjust your filters to see more events.' : paused ? 'Resume the stream to see new events.' : 'Waiting for the next event…'}</p>
      </div>}
    </div>
    <footer className="flex justify-between border-t border-line px-4 py-3 text-[11px] text-muted"><span>Newest first</span><span>All timestamps UTC</span></footer>
  </section>;
}
