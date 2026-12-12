import { ActionIcon, Badge, Collapse, Loader } from '@mantine/core';
import { IconArrowRight, IconCheck, IconChevronDown, IconClock, IconHandStop, IconPointFilled, IconRadar } from '@tabler/icons-react';
import { useId, useState } from 'react';
import type { WorkflowProgress, WorkflowStep } from './workflow-progress';

export function WorkflowTimeline({ progress, buffered, onFollow }: {
  progress: WorkflowProgress;
  buffered: ReadonlySet<string>;
  onFollow(id: string): void;
}) {
  const current = progress.steps.at(-1);
  const Icon = progress.state === 'candidate' ? IconCheck : progress.state === 'held' ? IconHandStop : current ? IconClock : IconRadar;
  return <section aria-label="Workflow timeline" className="min-w-0 overflow-hidden rounded-lg border border-line bg-white shadow-xs">
    <header className="flex min-h-9 items-center border-b border-line px-3 text-[13px] font-semibold">
      <h2>{current ? progress.title : 'Workflow monitor'}</h2>
    </header>
    <div className="grid gap-2.5 p-3">
      <div className={`rounded-md border px-2 py-0.5 ${progress.state === 'candidate' ? 'border-teal-200 bg-teal-50' : progress.state === 'held' ? 'border-amber-200 bg-amber-50' : current ? 'border-blue-200 bg-selected' : 'border-line bg-surface'}`}>
        {current ? <StepRow key={current.key} step={current} rule={progress.rule} buffered={buffered} onFollow={onFollow} current icon={current.diagnostic === 'checking' ? <Loader size={14} aria-hidden/> : <Icon size={15} aria-hidden/>}/>
          : <div role="status" className="flex min-h-7 items-center gap-2 text-xs"><Icon size={15} aria-hidden/><strong>Watching for a match</strong></div>}
      </div>
      {progress.steps.length > 1 && <div>
        <h3 className="text-[11px] font-semibold text-muted">Run history</h3>
        <ol className="m-0 list-none p-0">{progress.steps.slice(0, -1).map(step => <li key={step.key} className="grid grid-cols-[16px_minmax(0,1fr)] items-start gap-1.5">
          <IconPointFilled size={15} className="mt-1.5 text-accent" aria-hidden/>
          <StepRow step={step} rule={progress.rule} buffered={buffered} onFollow={onFollow}/>
        </li>)}</ol>
      </div>}
      {progress.state === 'candidate' && <div className="flex flex-wrap items-center gap-2 border-t border-line pt-2 text-xs text-muted">
        <IconArrowRight size={15} aria-hidden/>Next: Agent decision<Badge variant="outline" color="gray" size="sm" tt="none">Not connected</Badge>
      </div>}
    </div>
  </section>;
}

function StepRow({ step, rule, buffered, onFollow, current, icon }: {
  step: WorkflowStep; rule: string; buffered: ReadonlySet<string>; onFollow(id: string): void;
  current?: boolean; icon?: React.ReactNode;
}) {
  const [open, setOpen] = useState(false);
  const details = useId();
  return <div className="grid grid-cols-[minmax(0,1fr)_28px] items-start">
    <div role={current ? 'status' : undefined} className="flex min-h-7 items-center gap-2 text-xs">{icon}<strong className={current ? undefined : 'font-medium'}>{step.label}</strong></div>
    <ActionIcon size={28} variant="subtle" color="gray" aria-label={`${open ? 'Hide' : 'Show'} details: ${step.label}`} aria-expanded={open} aria-controls={details} onClick={() => setOpen(!open)}>
      <IconChevronDown size={15} className={open ? 'rotate-180' : undefined}/>
    </ActionIcon>
    <Collapse in={open} id={details} className="col-span-full">
      {step.note && <p className="mb-1 text-xs text-muted">{step.note}</p>}
      <dl className="grid grid-cols-[auto_minmax(0,1fr)] gap-x-2 gap-y-1 pb-1 text-xs wrap-anywhere">
        <dt>Rule</dt><dd><code>{rule}</code></dd>
        {step.diagnostic && <><dt>Step</dt><dd><code>{step.diagnostic}</code></dd></>}
        {step.branch && <><dt>Branch</dt><dd><code>{step.branch}</code></dd></>}
        {step.evidence.length > 0 && <><dt>Evidence</dt><dd>{step.evidence.map(id => buffered.has(id)
          ? <button className="block cursor-pointer font-mono text-accent underline" key={id} onClick={() => onFollow(id)}>{id}</button>
          : <code className="block" key={id}>{id}</code>)}</dd></>}
      </dl>
    </Collapse>
  </div>;
}
