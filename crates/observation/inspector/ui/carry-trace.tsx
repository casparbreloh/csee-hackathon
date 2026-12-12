import { useMemo, useRef, useState } from 'react';
import { Badge, Button, FileButton } from '@mantine/core';
import { IconActivity, IconAlertTriangle, IconBraces, IconFileText, IconFolderOpen, IconSitemap } from '@tabler/icons-react';
import { attemptOutcome, attemptTitle, elapsed, eventLabel, evidenceIds, field, groupTimeline, readTraceInputs, readTraceRecording,
  nextInputLabel, words, type InspectorMode, type Outcome, type TraceEvent, type TraceInputs, type TraceRun } from './carry-trace-data';
import { activeWatches, AttemptGraph, DetectionGraph, type Watch } from './carry-trace-graph';
import { BrowseTraceInputs, EvidenceList, ObservationDetails } from './carry-trace-evidence';
import { useCarryTrace } from './use-carry-trace';
import type { Observation } from './observation';

const colors: Record<Outcome, string> = { Held: 'yellow', Dropped: 'red', Shown: 'blue', Dismissed: 'gray', Verified: 'teal',
  Accepted: 'blue', Unverified: 'orange', 'In progress': 'gray' };

type Selection = { kind: 'attempt'; id: number } | { kind: 'event'; id: number } | { kind: 'watch'; id: string };

type EventDetailsProps = { event?: TraceEvent; observations?: ReadonlyMap<string, Observation>; onEvidence(id: string): void; onGraph(id: number): void };
function EventDetails({ event, observations, onEvidence, onGraph }: EventDetailsProps) {
  const attempt = event?.attempt_id;
  return <aside className="carry-details" aria-label="Event details" tabIndex={0}>
    {!event ? <div className="carry-placeholder"><IconBraces size={26} aria-hidden/><p>Select an item to inspect</p></div> : <>
      <h2 className="text-xs font-semibold">Event details</h2>
      <h3 className="mt-3 text-sm font-semibold">{eventLabel(event)}</h3>
      <dl className="carry-fields">
        <dt>Sequence</dt><dd className="font-mono">#{event.sequence}</dd>
        <dt>Elapsed</dt><dd className="font-mono">{elapsed(event.elapsed_us)}</dd>
        <dt>Emitter</dt><dd>{words(event.emitter)}</dd>
        {attempt != null && <><dt>Attempt</dt><dd className="font-mono">#{attempt}</dd></>}
        {event.agent_trace_id && <><dt>Agent trace</dt><dd className="font-mono">{event.agent_trace_id}</dd></>}
        {Object.entries(event.fact).filter(([key, value]) => key !== 'kind' && field(value) !== undefined).map(([key, value]) => (
          <div className="carry-field" key={key}><dt>{words(key)}</dt><dd>{field(value)}</dd></div>
        ))}
      </dl>
      <EvidenceList ids={evidenceIds(event)} observations={observations} onEvidence={onEvidence}/>
      {attempt != null && <Button className="mt-2" size="xs" variant="subtle" leftSection={<IconSitemap size={14}/>} onClick={() => onGraph(attempt)}>View attempt graph</Button>}
    </>}
  </aside>;
}

function EventButton({ event, selected, onSelect }: { event: TraceEvent; selected: boolean; onSelect(): void }) {
  return <button className="carry-event" data-gap={event.fact.kind === 'gap'} type="button" aria-pressed={selected} onClick={onSelect}>
    <span className="font-mono text-[11px] text-muted">{elapsed(event.elapsed_us)}</span>
    <span className="min-w-0 wrap-anywhere">{eventLabel(event)}</span>
    <span className="text-right text-[11px] text-muted">{words(event.emitter)}</span>
  </button>;
}

function TraceWarning({ children }: { children: string }) {
  return <p role="status" className="carry-warning"><IconAlertTriangle size={17} aria-hidden/>{children}</p>;
}

export function CarryTrace({ mode, liveObservations }: { mode: InspectorMode; liveObservations: ReadonlyMap<string, Observation> }) {
  const feed = useCarryTrace(mode.mode);
  const [recording, setRecording] = useState<TraceRun>();
  const [attachment, setAttachment] = useState<{ runId: string; inputs: TraceInputs }>();
  const [selection, select] = useState<Selection>();
  const [error, setError] = useState<string>();
  const [browse, setBrowse] = useState(false);
  const [evidence, setEvidence] = useState<string>();
  const generation = useRef(0);
  const resetRecording = useRef<() => void>(null);
  const resetInputs = useRef<() => void>(null);
  const header = recording?.header ?? feed.header;
  const events = recording?.events ?? feed.events;
  const inputs = attachment?.runId === header?.run_id ? attachment?.inputs : undefined;
  const { attempts, timeline } = useMemo(() => groupTimeline(events), [events]);
  const live = !recording && mode.mode === 'live-trace';
  const saved = !!recording || mode.mode === 'saved-trace';
  const disconnected = !recording && feed.connection === 'disconnected';
  const uncertain = !recording && feed.missing;
  const watches = useMemo(() => uncertain ? new Map<string, Watch>() : activeWatches(events), [events, uncertain]);
  const watching = live && !disconnected;
  const selectedWatch = selection?.kind === 'watch' ? watches.get(selection.id) : undefined;
  const selectedAttempt = selection?.kind === 'attempt' ? attempts.get(selection.id) : undefined;
  const selectedEvent = selection?.kind === 'event' ? events.find(event => event.sequence === selection.id) : undefined;
  const selectEvent = (id: number) => select({ kind: 'event', id });
  const selectAttempt = (id: number) => select({ kind: 'attempt', id });
  const incomplete = recording ? !recording.complete : saved && !!feed.header && (feed.complete === false || disconnected);
  const gaps = events.some(event => event.fact.kind === 'gap') || (!recording && (feed.missing || (feed.complete && feed.lossless === false)));
  const filename = recording?.filename ?? (saved ? mode.filename : undefined);
  const observations = live ? liveObservations : inputs?.observations;
  const observation = evidence ? observations?.get(evidence) : undefined;
  const source = saved ? filename ?? 'Saved run' : live ? 'Live run' : 'No live trace connected';

  function changeSource() {
    setAttachment(undefined);
    select(undefined);
    setBrowse(false);
    setEvidence(undefined);
  }
  async function openRecording(file: File | null) {
    if (!file) return;
    resetRecording.current?.();
    const request = ++generation.current;
    setError(undefined);
    try {
      const next = await readTraceRecording(file);
      if (request !== generation.current) return;
      setRecording(next);
      changeSource();
    } catch (reason) {
      if (request === generation.current) setError(reason instanceof Error ? reason.message : 'Could not open recording.');
    }
  }
  async function openInputs(file: File | null) {
    if (!file || !header) return;
    resetInputs.current?.();
    const { run_id: runId } = header;
    const request = ++generation.current;
    setError(undefined);
    try {
      const next = await readTraceInputs(file, runId);
      if (request === generation.current) setAttachment({ runId, inputs: next });
    } catch (reason) {
      if (request === generation.current) setError(reason instanceof Error ? reason.message : 'Could not open inputs.');
    }
  }
  function closeRecording() {
    generation.current++;
    setRecording(undefined);
    setError(undefined);
    changeSource();
  }

  return <section className="carry-trace" aria-label="Carry Trace">
    <header className="carry-top">
      <div className="carry-source" role="status">
        {saved ? <IconFileText size={17} aria-hidden/> : <IconActivity size={17} aria-hidden/>}
        <span className="wrap-anywhere">{source}</span>
        {(saved || live) && <Badge variant="light" color={disconnected ? 'red' : live && header ? 'teal' : 'gray'} tt="none">
          {disconnected ? 'Disconnected' : saved ? 'Saved' : header ? 'Connected' : 'Connecting…'}
        </Badge>}
      </div>
      <div className="carry-actions">
        {recording && <Button size="xs" variant="subtle" color="gray" onClick={closeRecording}>Close recording</Button>}
        {saved && header && <FileButton onChange={openInputs} resetRef={resetInputs} accept=".ndjson,.jsonl">
          {props => <Button {...props} size="xs" variant="default">Open inputs</Button>}
        </FileButton>}
        <FileButton onChange={openRecording} resetRef={resetRecording} accept=".ndjson,.jsonl">
          {props => <Button {...props} size="xs" variant="default" leftSection={<IconFolderOpen size={15}/>}>Open recording</Button>}
        </FileButton>
      </div>
    </header>
    {error && <p className="carry-error" role="alert">{error}</p>}
    {header ? <>
      <div className="carry-run">
        <p>Run <code>{header.run_id}</code></p>
        {inputs && <div className="carry-actions"><span>{inputs.filename}</span><Button variant="subtle" size="compact-xs" onClick={() => setBrowse(true)}>Browse inputs</Button></div>}
      </div>
      {disconnected && live && <TraceWarning>Live stream disconnected. Received events are still available.</TraceWarning>}
      {incomplete && <TraceWarning>Incomplete recording. No completion marker was found.</TraceWarning>}
      {gaps && <TraceWarning>Trace contains gaps. Some events are missing.</TraceWarning>}
      {inputs?.incomplete && <TraceWarning>Inputs are incomplete. Some observations or reads may be missing.</TraceWarning>}
      <div className="carry-workspace">
        <div className="carry-list">
          {watches.size > 0 && <section className="carry-watches" aria-labelledby="carry-watch-title">
            <header className="carry-list-header"><h2 id="carry-watch-title">{watching ? 'Watching' : 'Last recorded watches'}</h2><span>{watches.size} {watching ? 'active' : 'pending'}</span></header>
            <div className="carry-scroll" role="region" aria-label="Active watch list" tabIndex={0}>
              {[...watches.entries()].map(([key, watch]) => <button key={key} type="button" className="carry-watch" aria-pressed={selectedWatch?.key === key} onClick={() => select({ kind: 'watch', id: key })}>
                <IconSitemap size={16} aria-hidden/>
                <span><strong>{watch.title}</strong><small>{nextInputLabel(watch.next)}</small></span>
                <Badge color={watch.source === 'workflow' ? 'gray' : 'violet'} variant="light" tt="none">{watch.source === 'workflow' ? 'Workflow' : 'Learning'}</Badge>
              </button>)}
            </div>
          </section>}
          <section className="carry-timeline" aria-labelledby="carry-timeline-title">
            <header className="carry-list-header"><h2 id="carry-timeline-title">Timeline</h2><span>{attempts.size} {attempts.size === 1 ? 'attempt' : 'attempts'}</span></header>
            <div className="carry-scroll" role="region" aria-label="Attempt history" tabIndex={timeline.length ? 0 : undefined}>
              {timeline.map(row => {
                if ('id' in row) {
                  const outcome = attemptOutcome(row);
                  return <section className="carry-attempt" key={`attempt-${row.id}`} aria-label={`Attempt ${row.id}`}>
                    <h3><button className="carry-attempt-button" type="button" aria-pressed={selectedAttempt?.id === row.id} onClick={() => selectAttempt(row.id)}>
                      <IconSitemap size={16} aria-hidden/><span>Attempt {row.id}</span><span className="carry-origin">{attemptTitle(row)}</span>
                      <Badge variant="light" color={colors[outcome]} tt="none">{outcome}</Badge>
                    </button></h3>
                    {row.events.map(event => <EventButton key={event.sequence} event={event} selected={selectedEvent?.sequence === event.sequence} onSelect={() => selectEvent(event.sequence)}/>)}
                  </section>;
                }
                return <div className="carry-unscoped" key={`event-${row.sequence}`}>
                  <EventButton event={row} selected={selectedEvent?.sequence === row.sequence} onSelect={() => selectEvent(row.sequence)}/>
                </div>;
              })}
              {attempts.size === 0 && <div className="carry-placeholder"><IconActivity size={24} aria-hidden/><h3>No attempts recorded</h3></div>}
            </div>
          </section>
        </div>
        {selectedWatch ? <DetectionGraph watch={selectedWatch} observations={observations} onEvidence={setEvidence}/>
          : selectedAttempt ? <AttemptGraph attempt={selectedAttempt} observations={observations} onEvidence={setEvidence} onEvent={selectEvent}/>
          : (timeline.length > 0 || watches.size > 0) && <EventDetails event={selectedEvent} observations={observations} onEvidence={setEvidence} onGraph={selectAttempt}/>}
      </div>
    </> : <div className="carry-workspace carry-placeholder">
      <IconActivity size={24} aria-hidden/>
      <h2>{disconnected ? 'Trace unavailable' : live || saved ? 'Waiting for trace header' : 'No live run'}</h2>
    </div>}
    {browse && inputs && !observation && <BrowseTraceInputs inputs={inputs} onClose={() => setBrowse(false)} onEvidence={setEvidence}/>}
    <ObservationDetails item={observation} onClose={() => setEvidence(undefined)}/>
  </section>;
}
