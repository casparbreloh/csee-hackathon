import { record } from './observation';

export type WorkflowStep = { key: string; label: string; note?: string; evidence: string[]; diagnostic: string; branch?: string };
export type WorkflowProgress = {
  title: string;
  rule: string;
  state: 'watching' | 'pending' | 'held' | 'candidate';
  steps: WorkflowStep[];
};

function isStep(value: unknown): value is WorkflowStep {
  return record(value) && typeof value.key === 'string' && typeof value.label === 'string'
    && typeof value.diagnostic === 'string'
    && (value.note === undefined || typeof value.note === 'string')
    && (value.branch === undefined || typeof value.branch === 'string')
    && Array.isArray(value.evidence) && value.evidence.every(id => typeof id === 'string');
}

export function isWorkflowProgress(value: unknown): value is WorkflowProgress {
  return record(value) && typeof value.title === 'string' && typeof value.rule === 'string'
    && (value.state === 'watching' || value.state === 'pending' || value.state === 'held' || value.state === 'candidate')
    && Array.isArray(value.steps) && value.steps.length <= 24 && value.steps.every(isStep);
}
