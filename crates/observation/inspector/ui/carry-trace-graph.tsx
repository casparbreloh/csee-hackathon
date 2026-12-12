import { Fragment, type ReactNode } from 'react';
import { IconArrowDown } from '@tabler/icons-react';
import { appName, type Observation } from './observation';
import { attemptTitle, eventLabel, evidenceIds, inputLabel, nextInputLabel, traceInputNodes,
  type Attempt, type TraceEvent, type TraceInputNode } from './carry-trace-data';
import { EvidenceList } from './carry-trace-evidence';

function FlowNode({ title, children, recorded }: { title: string; children?: ReactNode; recorded: boolean }) {
  return <section className="carry-node" data-recorded={recorded}>
    <h4>{title}</h4>
    {children ?? <p className="text-muted">Not recorded</p>}
  </section>;
}

function Edge({ recorded }: { recorded: boolean }) {
  return <div className="carry-edge" data-recorded={recorded} aria-hidden="true"><IconArrowDown size={16}/></div>;
}

const stages = [
  { title: 'Detect a match', kind: ['matched', 'proposed'] },
  { title: 'Decide what to suggest', kind: ['held', 'dropped', 'preparing', 'prepared', 'ready'] },
  { title: 'Show the suggestion', kind: ['presentation'], action: ['shown', 'unavailable'] },
  { title: 'Wait for a response', kind: ['presentation', 'acceptance'], action: ['tab', 'esc', 'expired', 'interrupted'] },
  { title: 'Apply and verify', kind: ['effect', 'execution_finished'] },
];

export function AttemptGraph({ attempt, observations, onEvidence, onEvent }: {
  attempt: Attempt; observations?: ReadonlyMap<string, Observation>; onEvidence(id: string): void; onEvent(sequence: number): void;
}) {
  const origin = attemptTitle(attempt);
  const ids = [...new Set(attempt.events.flatMap(evidenceIds))];
  const observedInputs = attempt.events.filter(event => event.fact.kind === 'inputs').flatMap(event => traceInputNodes(event.fact.inputs));
  const evidence: TraceInputNode[] = observedInputs.length ? observedInputs : ids.map(id => {
    const observation = observations?.get(id);
    return { title: (observation && appName(observation)) || 'Evidence observation', seen: true, observation_id: id };
  });
  return <aside className="carry-details" aria-label={`Graph for attempt ${attempt.id}`} tabIndex={0}>
    <p className="mb-1 text-xs text-muted">Attempt {attempt.id}</p>
    <h2 className="mb-3 text-[13px] font-semibold">{origin}</h2>
    {evidence.length ? <>
      <div className="carry-inputs" aria-label="Detection evidence">
        {evidence.map((input, index) => <InputNode key={index} input={input} observations={observations} onEvidence={onEvidence}/>)}
      </div>
      {evidence.length > 1 && <div className="carry-merge" aria-hidden="true"/>}
      <Edge recorded/>
    </> : null}
    {stages.map((stage, index) => {
      const events = attempt.events.filter(({ fact }) => stage.kind.includes(fact.kind)
        && (fact.kind !== 'presentation' || stage.action?.includes(String(fact.action))));
      return <Fragment key={stage.title}>
        {index > 0 && <Edge recorded={events.length > 0}/>}
        <FlowNode title={stage.title} recorded={events.length > 0}>
          {events.length ? events.map(event => <button key={event.sequence} className="carry-fact" type="button" onClick={() => onEvent(event.sequence)}>{eventLabel(event)}</button>) : undefined}
        </FlowNode>
      </Fragment>;
    })}
  </aside>;
}

export type Watch = {
  key: string; title: string; source: 'workflow' | 'learned';
  inputs: TraceInputNode[]; next: string;
};

function InputNode({ input, observations, onEvidence }: { input: TraceInputNode; observations?: ReadonlyMap<string, Observation>; onEvidence(id: string): void }) {
  return <FlowNode title={inputLabel(input.title)} recorded={input.seen}>
    {input.observation_id ? <EvidenceList ids={[input.observation_id]} observations={observations} onEvidence={onEvidence}/>
      : <p className="text-muted">{input.seen ? 'Observed' : 'Waiting'}</p>}
  </FlowNode>;
}

export function activeWatches(events: TraceEvent[]) {
  const watches = new Map<string, Watch>();
  for (const { fact } of events) {
    if (fact.kind === 'gap') watches.clear();
    if (fact.kind === 'watch_cleared' && typeof fact.key === 'string') watches.delete(fact.key);
    if (fact.kind === 'watch' && typeof fact.key === 'string' && typeof fact.title === 'string'
      && (fact.source === 'workflow' || fact.source === 'learned') && typeof fact.next === 'string') {
      watches.set(fact.key, { key: fact.key, title: fact.title, source: fact.source, next: fact.next, inputs: traceInputNodes(fact.inputs) });
    }
  }
  return watches;
}

export function DetectionGraph({ watch, observations, onEvidence }: { watch: Watch; observations?: ReadonlyMap<string, Observation>; onEvidence(id: string): void }) {
  return <aside className="carry-details" aria-label={`Detection graph for ${watch.title}`} tabIndex={0}>
    <p className="mb-1 text-xs text-muted">{watch.source === 'workflow' ? 'Configured workflow' : 'Learning'}</p>
    <h2 className="mb-3 text-[13px] font-semibold">{watch.title}</h2>
    <div className="carry-inputs" aria-label="Detector inputs">
      {watch.inputs.map((input, index) => <InputNode key={index} input={input} observations={observations} onEvidence={onEvidence}/>)}
    </div>
    {watch.inputs.length > 1 && <div className="carry-merge" aria-hidden="true"/>}
    <Edge recorded={false}/>
    <FlowNode title="Next input" recorded={false}><p className="text-muted">{nextInputLabel(watch.next)}</p></FlowNode>
  </aside>;
}
