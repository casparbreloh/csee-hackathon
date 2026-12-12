import { expect, type BrowserContext, type Page } from '@playwright/test';
import type { ServerResponse } from 'node:http';
import { InspectorDriver } from './inspector-driver';

const run = 'fictional-run';
const header = { record: 'header', version: 2, run_id: run, started_unix_us: 0 };
const cause = { session_id: 'fixture', cursor: 9, observation_id: 'fixture:9', evidence_event_ids: ['fixture:8', 'fixture:9'] };
const row = (sequence: number, emitter: string, fact: Record<string, unknown>, attempt: number | null = 1) => ({
  record: 'event', event: { run_id: run, sequence, elapsed_us: 1534000 + (sequence - 1) * 1000, emitter, attempt_id: attempt,
    cause: attempt === null ? null : cause, agent_trace_id: null, fact },
});
const matched = row(1, 'observation', { kind: 'matched', workflow: 'numbers-to-finder' });
const ready = row(2, 'agent', { kind: 'ready', app: 'Finder', effects: 2 });
const shown = row(3, 'desktop', { kind: 'presentation', action: 'shown' });
const tab = row(4, 'desktop', { kind: 'presentation', action: 'tab' });
const firstVerified = row(5, 'agent', { kind: 'effect', index: 0, stage: 'read_back', result: 'passed' });
const secondVerified = row(6, 'agent', { kind: 'effect', index: 1, stage: 'read_back', result: 'passed' });
const readAgain = row(7, 'agent', { kind: 'effect', index: 0, stage: 'read_back', result: 'passed' });
const executionFinished = row(8, 'agent', { kind: 'execution_finished', verified: true });
const gap = row(1, 'collector', { kind: 'gap', reason: 'producer_busy', missed: 3 }, null);
const learned = row(1, 'agent', { kind: 'proposed', source: 'learned' });
const learnedInputs = row(2, 'agent', { kind: 'inputs', key: 'learned:1', inputs: [
  { title: 'First demonstration', seen: true, observation_id: 'fixture:7' },
  { title: 'Second demonstration', seen: true, observation_id: null },
  { title: 'New item presence', seen: true, observation_id: null },
] });
const fileMove = { schema_version: 1, session_id: 'fixture', event_id: 'fixture:7', sequence: 7, observed_at_ms: 99, captured_at_ms: 100,
  source: 'live_macos', kind: 'file_moved', from: '/fictional/Inbox/scan.pdf', to: '/fictional/Filed/scan.pdf' };
const numbers = { schema_version: 1, session_id: 'fixture', event_id: 'fixture:8', sequence: 8, observed_at_ms: 100, captured_at_ms: 101,
  source: 'live_macos', kind: 'selection_changed', app: { pid: 28, bundle_id: 'com.apple.iWork.Numbers', name: 'Numbers' },
  window_title: 'Purchase Requests', selection: { state: 'selected', value: 'P-104' } };
const lines = (...records: object[]) => records.map(record => JSON.stringify(record)).join('\n') + '\n';

type Mode = 'events' | 'live-trace' | 'saved-trace';
export class TraceDriver {
  private inspector: InspectorDriver;
  private stream?: ServerResponse;
  constructor(private page: Page, context: BrowserContext) { this.inspector = new InspectorDriver(page, context); }

  async open(mode: Mode = 'events') {
    await this.inspector.open(false, false, (path, response) => {
      if (path === '/api/inspector-mode') {
        response.writeHead(200, { 'Content-Type': 'application/json' }).end(JSON.stringify({ mode, filename: 'interrupted.ndjson' }));
        return true;
      }
      if (path === '/api/carry-trace') {
        this.stream = response;
        response.writeHead(200, { 'Content-Type': 'text/event-stream', 'Cache-Control': 'no-store' });
        this.send('header', header);
        if (mode === 'saved-trace') {
          this.send('end', { complete: false, lossless: false });
          response.end();
        }
        return true;
      }
      return false;
    });
    if (mode === 'events') await expect(this.page.getByRole('tab', { name: 'Events' })).toHaveAttribute('aria-selected', 'true');
  }
  async dispose() { this.stream?.destroy(); await this.inspector.dispose(); }
  private send(kind: string, value: object) {
    if (!this.stream) throw new Error('Trace stream has not connected');
    this.stream.write(`event: ${kind}\ndata: ${JSON.stringify(value)}\n\n`);
  }
  async openTraceTab() { await this.page.getByRole('tab', { name: 'Carry Trace' }).click(); }
  async publishLiveEvidence() {
    await this.inspector.waitForEventSubscription();
    await this.inspector.publishSelection('fixture:8');
  }
  async shouldShowLiveEvidenceInEvents() {
    await this.inspector.switchView('Events');
    await this.inspector.shouldShowEvents(['fixture:8']);
    await this.inspector.selectEvent('fixture:8');
    await this.inspector.shouldShowDetails('fixture:8');
  }
  async dismissEvidence() {
    await this.page.keyboard.press('Escape');
    await expect(this.page.getByRole('dialog', { name: 'Evidence observation' })).toBeHidden();
  }
  private async openFile(label: string, filename: string, body: string) {
    const chooser = this.page.waitForEvent('filechooser');
    await this.page.getByRole('button', { name: label, exact: true }).click();
    await (await chooser).setFiles({ name: filename, mimeType: 'application/x-ndjson', buffer: Buffer.from(body) });
  }
  async openHeaderOnlyFile() { await this.openFile('Open recording', 'interrupted.ndjson', lines(header)); }
  async openLongRecording() {
    await this.page.setViewportSize({ width: 1200, height: 620 });
    const attempts = Array.from({ length: 20 }, (_, index) => {
      const attempt = index + 1;
      return row(attempt, 'observation', { kind: 'matched', workflow: 'numbers-to-finder' }, attempt);
    });
    await this.openFile('Open recording', 'long-run.ndjson', lines(header, ...attempts, { record: 'complete', last_sequence: attempts.length }));
  }
  async shouldShowLatestAttemptWithoutScrolling() {
    const timeline = this.page.getByRole('region', { name: 'Timeline' });
    const newest = timeline.getByRole('button', { name: /^Attempt \d+/ }).first();
    await expect(newest).toHaveAccessibleName(/^Attempt 20 /);
    await expect(newest).toBeInViewport();
  }
  async scrollToOldestAttempt() {
    const timeline = this.page.getByRole('region', { name: 'Timeline' });
    const oldest = timeline.getByRole('button', { name: /^Attempt 1 / });
    await oldest.scrollIntoViewIfNeeded();
    await expect(oldest).toBeInViewport();
  }
  async shouldKeepInspectorControlsVisible() {
    await expect(this.page.getByRole('tab', { name: 'Carry Trace' })).toBeInViewport();
    await expect(this.page.getByRole('heading', { name: 'Timeline' })).toBeInViewport();
    await expect.poll(() => this.page.evaluate(() => window.scrollY)).toBe(0);
  }
  async openTruncatedFile() { await this.openFile('Open recording', 'truncated.ndjson', lines(header, matched) + '{"record":'); }
  async openCompleteFileWithGap() { await this.openFile('Open recording', 'gap.ndjson', lines(header, gap, { record: 'complete', last_sequence: 1 })); }
  async openCompletedWorkflowFile() { await this.openFile('Open recording', 'workflow.ndjson', lines(header, matched, ready, shown, tab, firstVerified, secondVerified, readAgain, executionFinished, { record: 'complete', last_sequence: 8 })); }
  async openLearnedFile() { await this.openFile('Open recording', 'learned.ndjson', lines(header, learned, learnedInputs, { record: 'complete', last_sequence: 2 })); }
  async openLearnedInputs() {
    await this.openFile('Open inputs', 'inputs.ndjson', lines({ record: 'header', version: 1, run_id: run },
      { record: 'input', input: { kind: 'observation', event: fileMove } }, { record: 'complete', missed: 0 }));
  }
  async inspectLearningDemonstration() {
    await this.page.getByRole('button', { name: 'Inspect evidence fixture:7' }).click();
    const dialog = this.page.getByRole('dialog', { name: 'Evidence observation' });
    await expect(dialog.getByText('/fictional/Inbox/scan.pdf', { exact: true })).toBeVisible();
    await expect(dialog.getByText('/fictional/Filed/scan.pdf', { exact: true })).toBeVisible();
  }
  async openInputsFile(runId = run) {
    await this.openFile('Open inputs', 'inputs.ndjson', lines({ record: 'header', version: 1, run_id: runId },
      { record: 'input', input: { kind: 'observation', event: numbers } }, { record: 'complete', missed: 0 }));
  }
  async shouldShowConnected() { await expect(this.page.getByText('Connected', { exact: true })).toBeVisible(); }
  async shouldShowIncomplete() { await expect(this.page.getByText(/Incomplete recording/)).toBeVisible(); }
  async shouldShowNoAttempts() { await expect(this.page.getByText('No attempts recorded', { exact: true })).toBeVisible(); }
  async shouldShowGap() { await expect(this.page.getByRole('button', { name: /3 events missing/ })).toBeVisible(); }
  async shouldNotShowIncomplete() { await expect(this.page.getByText(/Incomplete recording/)).toHaveCount(0); }
  async selectAttempt() { await this.page.getByRole('button', { name: /^Attempt 1/ }).click(); }
  async shouldShowWorkflowGraph() {
    const graph = this.page.getByRole('complementary', { name: 'Graph for attempt 1' });
    await expect(graph.getByText('Numbers to Finder', { exact: true })).toBeVisible();
    await expect(graph.getByText('Apply and verify', { exact: true })).toBeVisible();
    await graph.getByRole('button', { name: /Request IDs matched/ }).click();
  }
  async shouldShowLearnedGraph() {
    const graph = this.page.getByRole('complementary', { name: 'Graph for attempt 1' });
    await expect(graph.getByText('Learned routine', { exact: true })).toBeVisible();
    await expect(graph.getByText('First demonstration', { exact: true })).toBeVisible();
    await expect(graph.getByText('Apply and verify', { exact: true })).toBeVisible();
  }
  async shouldShowMatchDetails() {
    const details = this.page.getByRole('complementary', { name: 'Event details' });
    await expect(details.getByText('fixture:8', { exact: true })).toBeVisible();
    await expect(details.getByText('+1.534 s', { exact: true })).toBeVisible();
    await expect(details.getByText('Observation', { exact: true })).toBeVisible();
  }
  async shouldShowReadBacks(count: number) { await expect(this.page.getByRole('button', { name: /Read Back passed/ })).toHaveCount(count); }
  async shouldUseCompactTimelineText() {
    await expect(this.page.getByText('Attempt 1', { exact: true })).toHaveCSS('font-size', '13px');
    await expect(this.page.getByText('Tab pressed', { exact: true })).toHaveCSS('font-size', '12px');
  }
  async shouldShowOutcome(outcome: string) { await expect(this.page.getByRole('button', { name: new RegExp(`^Attempt 1.*${outcome}$`) })).toBeVisible(); }
  startAttempt() { for (const event of [matched, ready, shown, tab, firstVerified]) this.send('trace', event); }
  readBackSecondEffect() { this.send('trace', secondVerified); }
  finishAttempt() { this.send('trace', readAgain); this.send('trace', executionFinished); }
  disconnect() { this.stream?.destroy(); }
  async shouldShowDisconnected() { await expect(this.page.getByText('Disconnected', { exact: true })).toBeVisible(); }
  async inspectEvidence() { await this.page.getByRole('button', { name: 'Inspect evidence fixture:8' }).click(); }
  async shouldShowOriginalObservation() {
    const dialog = this.page.getByRole('dialog', { name: 'Evidence observation' });
    await expect(dialog.getByText('P-104', { exact: true })).toBeVisible();
    await expect(dialog.getByText('Numbers', { exact: true })).toBeVisible();
  }
  async shouldRejectWrongRun() { await expect(this.page.getByText(/Inputs belong to a different Carry run/)).toBeVisible(); }
  async browseInputs() { await this.page.getByRole('button', { name: 'Browse inputs', exact: true }).click(); }
  async pickNumbersObservation() { await this.page.getByRole('button', { name: /Numbers.*selection_changed/ }).click(); }
  publishConcurrentWatches() {
    this.send('trace', row(1, 'observation', { kind: 'watch', key: 'numbers-finder', title: 'Numbers to Finder', source: 'workflow',
      status: 'pending', next: 'finder.request_id', inputs: [{ title: 'numbers.request_id', seen: true, observation_id: 'fixture:8' },
        { title: 'finder.request_id', seen: false, observation_id: null }] }, null));
    this.send('trace', row(2, 'agent', { kind: 'watch', key: 'learn:1', title: 'Repeated cell edit', source: 'learned',
      status: 'pending', next: 'Observe another demonstration', inputs: [{ title: 'First demonstration', seen: true, observation_id: null },
        { title: 'Second demonstration', seen: false, observation_id: null }] }, null));
  }
  clearWorkflowWatch() { this.send('trace', row(3, 'observation', { kind: 'watch_cleared', key: 'numbers-finder' }, null)); }
  async shouldShowConcurrentWatches() {
    const watches = this.page.getByRole('region', { name: 'Watching' });
    await expect(watches.getByRole('button', { name: /Numbers to Finder.*Waiting for Finder request ID/ })).toBeVisible();
    await expect(watches.getByText('Repeated cell edit', { exact: true })).toHaveCSS('font-size', '12px');
    await watches.getByRole('button', { name: /Repeated cell edit/ }).click();
    await expect(this.page.getByRole('complementary', { name: /Detection graph for Repeated cell edit/ }).getByText('Second demonstration', { exact: true })).toBeVisible();
  }
  async shouldOnlyWatchLearning() {
    const watches = this.page.getByRole('region', { name: 'Watching' });
    await expect(watches.getByRole('button')).toHaveCount(1);
    await expect(watches.getByRole('button', { name: /Repeated cell edit/ })).toBeVisible();
  }
}
