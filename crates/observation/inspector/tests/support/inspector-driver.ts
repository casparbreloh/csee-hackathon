import { expect, type BrowserContext, type Page } from '@playwright/test';
import { createServer, type Server, type ServerResponse } from 'node:http';
import { readFile } from 'node:fs/promises';
import { resolve, sep } from 'node:path';

const mail = { pid: 10, bundle_id: 'com.example.mail', name: 'Mail' };
const invoices = { pid: 20, bundle_id: 'com.example.invoices', name: 'Invoices' };
const numbers = { pid: 30, bundle_id: 'com.apple.Numbers', name: 'Numbers' };
const finder = { pid: 40, bundle_id: 'com.apple.finder', name: 'Finder' };
const requestSelection = { kind: 'selection_changed', app: numbers, window_title: 'Carry Observation Requests', selection: { state: 'selected', value: 'P-104' } };
const fileSelection = { kind: 'selection_changed', app: finder, window_title: 'Carry Observation Intake', selection: { state: 'selected', value: 'P-104.txt' } };
type Filters = { app: string; kind: string; source: string; search: string };
function fixture(id: string, change: Record<string, unknown>, timestamp?: number) {
  const sequence = Number(id.split(':')[1]);
  const time = timestamp ?? 1_700_000_000_000 + sequence;
  return { schema_version: 1, session_id: 'fixture', event_id: id, sequence, observed_at_ms: time, captured_at_ms: time + 1, source: 'live_macos', ...change };
}
const typical = { kind: 'app_activated', app: mail };
const examples = [
  fixture('fixture:1', { kind: 'accessibility_permission', granted: true }),
  fixture('fixture:2', { kind: 'element_focused', app: invoices, element: { role: 'AXTextArea', label: 'Invoice', value: 'INV-118' } }),
  fixture('fixture:3', { kind: 'window_focused', app: mail, title: 'INV-118' }),
  fixture('fixture:4', { kind: 'element_focused', app: mail, element: { role: 'AXTextArea', label: 'Body', value: 'Follow up on INV-118.' } }),
  fixture('fixture:5', { kind: 'element_focused', app: mail, element: { role: 'AXTextArea', label: 'Body', value: 'Draft' } }),
];

export class InspectorDriver {
  private server?: Server;
  private response?: ServerResponse;
  private subscriptions = 0;
  private purchaseMode = false;
  private profiles: unknown = null;
  private events = new Map<string, ReturnType<typeof fixture>>();
  constructor(private page: Page, private context: BrowserContext) {}

  async open(purchaseMode = false, signalReplay = false, configure?: (path: string | undefined, response: ServerResponse) => boolean) {
    this.purchaseMode = purchaseMode;
    if (purchaseMode) this.profiles = JSON.parse(await readFile('../profiles/purchase.v1.json', 'utf8'));
    const dist = resolve('dist');
    const server = createServer(async (req, res) => {
      if (configure?.(req.url, res)) return;
      if (req.url === '/api/events') {
        this.subscriptions++;
        this.response = res;
        res.writeHead(200, { 'Content-Type': 'text/event-stream', 'Cache-Control': 'no-store' });
        const emptyContext = { kind: 'purchase_replay_context', schema_version: 1, session_id: '', sequence: 0,
          last_event_id: '', granted: false, app: null, request: null, finder_baseline: null };
        this.send('capture_status', { state: 'running', purchase_mode: purchaseMode, signal_replay: signalReplay,
          workflow_progress: purchaseMode ? this.purchaseProgress() : null,
          replay_context: purchaseMode ? emptyContext : null, replay_profiles: this.profiles });
        return;
      }
      const target = resolve(dist, `.${req.url === '/' ? '/index.html' : req.url}`);
      if (!target.startsWith(dist + sep)) { res.writeHead(404).end(); return; }
      try {
        const body = await readFile(target);
        const mime = target.endsWith('.html') ? 'text/html' : target.endsWith('.css') ? 'text/css' : 'application/javascript';
        res.writeHead(200, { 'Content-Type': mime }).end(body);
      } catch { res.writeHead(404).end(); }
    });
    this.server = server;
    await new Promise<void>((ready, reject) => { server.once('error', reject); server.listen(0, '127.0.0.1', ready); });
    const address = server.address();
    if (!address || typeof address === 'string') throw new Error('Inspector fixture did not bind');
    const url = `http://127.0.0.1:${address.port}`;
    await this.context.grantPermissions(['clipboard-read', 'clipboard-write'], { origin: url });
    await this.page.addInitScript(() => {
      const BrowserEventSource = window.EventSource;
      window.EventSource = class ObservedEventSource extends BrowserEventSource {
        constructor(...args: ConstructorParameters<typeof EventSource>) {
          super(...args);
          this.addEventListener('observation', event => { document.documentElement.dataset.lastFixtureEvent = JSON.parse(event.data).event_id; });
          this.addEventListener('purchase_observation', event => { document.documentElement.dataset.lastFixtureEvent = JSON.parse(event.data).observation.event_id; });
        }
      };
    });
    await this.page.goto(url);
    if (!configure) await this.shouldShowLive();
  }

  async dispose() {
    this.response?.destroy();
    if (this.server) {
      const server = this.server;
      await new Promise<void>((done, reject) => {
        server.close(error => error ? reject(error) : done());
        server.closeAllConnections();
      });
    }
  }

  private send(kind: string, body: unknown) {
    if (!this.response || this.response.destroyed) throw new Error('Stream is disconnected');
    this.response.write(`event: ${kind}\ndata: ${JSON.stringify(body)}\n\n`);
  }

  private emit(event: ReturnType<typeof fixture>) {
    this.events.set(event.event_id, event);
    if (this.purchaseMode) {
      this.send('purchase_observation', { observation: event, diagnostic: null, replay_context: this.replayContext(event), workflow_progress: this.purchaseProgress() });
    } else this.send('observation', event);
  }

  private replayContext({ session_id, sequence, event_id }: ReturnType<typeof fixture>) {
    return { kind: 'purchase_replay_context', schema_version: 1, session_id, sequence, last_event_id: event_id, granted: true,
      app: finder, request: { id: 'P-104', event_id: 'fixture:3', at_ms: 1_700_000_000_003 },
      finder_baseline: { selection: { state: 'selected', value: 'P-105.txt' }, event_id: 'fixture:5' } };
  }

  private async waitForDispatch(id: string) {
    await expect(this.page.locator('html')).toHaveAttribute('data-last-fixture-event', id);
  }

  async openWithEvents(ids: string[]) {
    await this.open();
    for (const id of ids) await this.publishEvent(id);
    await this.shouldShowEvents([...ids].reverse());
  }

  private eventButton(id: string) { return this.page.getByRole('button', { name: `Inspect ${id}`, exact: true }); }
  private details() { return this.page.getByRole('complementary', { name: 'Event details' }); }
  async selectEvent(id: string) { await this.eventButton(id).click(); }
  async switchView(name: 'Events' | 'Carry Trace') {
    await this.page.getByRole('tablist', { name: 'Inspector views' }).getByRole('tab', { name, exact: true }).click();
  }

  async waitForEventSubscription() {
    await expect.poll(() => this.subscriptions).toBeGreaterThan(0);
  }

  async publishSelection(id: string, selection: Record<string, unknown> = requestSelection.selection, windowTitle: string | null = requestSelection.window_title) {
    this.emit(fixture(id, { ...requestSelection, selection, window_title: windowTitle }));
    await this.waitForDispatch(id);
  }

  async publishPurchaseDecision(id: string, status: 'held' | 'triggered', evidenceIds: string[], reason?: string) {
    const observation = fixture(id, status === 'held' && reason === 'id_mismatch'
      ? { ...fileSelection, selection: { state: 'selected', value: 'P-105.txt' } } : fileSelection);
    this.events.set(id, observation);
    const workflow_progress = status === 'triggered'
      ? this.purchaseProgress('candidate', 'Candidate ready', evidenceIds)
      : this.purchaseProgress('held', reason === 'stream_gap' ? 'Stream gap' : 'Request and file IDs differ', [...new Set([...evidenceIds, id])]);
    this.send('purchase_observation', { observation, diagnostic: { status, evidence_event_ids: evidenceIds, reason }, replay_context: this.replayContext(observation), workflow_progress });
    await this.waitForDispatch(id);
  }

  private purchaseProgress(state = 'watching', label?: string, evidence: string[] = []) {
    return { title: 'Numbers → Finder', rule: 'numbers-to-finder', state,
      steps: label ? [{ key: state, label, evidence, diagnostic: state }] : [] };
  }

  async publishUnrelatedActivity(id: string) {
    const observation = fixture(id, typical);
    this.send('purchase_observation', { observation, diagnostic: null, replay_context: {
      ...this.replayContext(observation), request: null
    }, workflow_progress: this.purchaseProgress() });
    await this.waitForDispatch(id);
  }

  async bindWorkflowRequest(id: string, value: string) {
    const observation = fixture(id, { ...requestSelection, selection: { state: 'selected', value } });
    this.events.set(id, observation);
    this.send('purchase_observation', { observation, diagnostic: null, replay_context: {
      ...this.replayContext(observation), request: { id: value, event_id: id, at_ms: observation.observed_at_ms }
    }, workflow_progress: this.purchaseProgress('pending', 'Waiting for the matching file', [id]) });
    await this.waitForDispatch(id);
  }

  async shouldExplainUnavailableCapture() {
    await this.shouldShowEvents([]);
    await expect(this.page.getByText('Named-signal replay has no capture events.', { exact: true })).toBeVisible();
  }

  async publishWorkflowProgress(label: string, state: 'pending' | 'held') {
    this.send('workflow_progress', { title: 'Archive reviewed request', rule: 'ambiguous-archive', state,
      steps: [{ key: state, label, evidence: ['archive-demo:2'], diagnostic: state === 'pending' ? 'checking' : 'decide' }] });
  }

  private workflow() { return this.page.getByRole('region', { name: 'Workflow timeline' }); }

  async shouldShowWorkflowStep(label: string) {
    await expect(this.workflow().getByRole('status')).toHaveText(label);
  }

  async followWorkflowEvidence(id: string) {
    await this.workflow().getByRole('button', { name: 'Show details: Candidate ready', exact: true }).click();
    await this.workflow().getByRole('button', { name: id, exact: true }).click();
  }

  async shouldShowPurchaseMode(shown: boolean) { await expect(this.page.getByText('Purchase mode', { exact: true })).toHaveCount(shown ? 1 : 0); }

  async shouldShowSelection(state: string, value: string, window: string) {
    const panel = this.details().getByRole('tabpanel');
    for (const [label, expected] of [['Selection', state], ['Value', value], ['Window', window]] as const) {
      await expect(panel.getByText(label, { exact: true }).locator('+ dd')).toHaveText(expected);
    }
  }

  async shouldShowDecision(id: string, status: 'Held' | 'Triggered', reason: string) {
    const label = `${status === 'Held' ? 'Hold' : 'Trigger'}: ${reason}`;
    await expect(this.page.getByRole('row').filter({ has: this.eventButton(id) }).getByText(label, { exact: true })).toBeVisible();
    await expect(this.details().getByRole('tabpanel').getByText(label, { exact: true })).toBeVisible();
  }

  async shouldLabelPurchaseEvidence() {
    await expect(this.details().getByText('Numbers request', { exact: true })).toBeVisible();
    await expect(this.details().getByText('Finder selection', { exact: true })).toBeVisible();
  }

  async followEvidence(id: string) { await this.details().getByRole('button', { name: id, exact: true }).click(); }
  async shouldFocusSelectedRow(id: string) {
    await expect(this.eventButton(id)).toBeFocused();
    await expect(this.eventButton(id)).toHaveAttribute('aria-pressed', 'true');
    await this.shouldShowDetails(id);
  }

  async shouldShowUnavailableEvidence(id: string) {
    await expect(this.details().getByRole('tabpanel').getByText(id, { exact: true })).toBeVisible();
    await expect(this.details().getByRole('button', { name: id, exact: true })).toHaveCount(0);
    await expect(this.details().getByRole('link', { name: id, exact: true })).toHaveCount(0);
  }

  async shouldSearchFor(value: string) { await expect(this.page.getByRole('textbox', { name: 'Search events' })).toHaveValue(value); }

  async shouldShowExactObservationJson(id: string) {
    await this.details().getByRole('tab', { name: 'JSON' }).click();
    const json = JSON.stringify(this.events.get(id), null, 2);
    await expect.poll(() => this.details().getByRole('tabpanel').locator('pre').textContent()).toBe(json);
    await this.copySelectedEvent();
    await expect.poll(() => this.page.evaluate(() => navigator.clipboard.readText())).toBe(json);
  }
  async publishNextEventWithEarlierTimestamp(id: string) {
    this.emit(fixture(id, typical, 1_699_999_999_999));
    await this.waitForDispatch(id);
  }

  private rows() { return this.page.getByRole('table').getByRole('button', { name: /^Inspect / }); }

  async shouldShowEvents(ids: string[]) {
    await expect(this.rows()).toHaveCount(ids.length);
    for (const [index, id] of ids.entries()) await expect(this.rows().nth(index)).toHaveAccessibleName(`Inspect ${id}`);
  }

  async shouldShowDetails(id: string) { await expect(this.details().locator(':scope > p').and(this.page.getByText(id, { exact: true }))).toBeVisible(); }
  async shouldShowMatchingOverviewAndJson(id: string) {
    const fixture = this.events.get(id);
    if (!fixture) throw new Error(`Unknown fixture: ${id}`);
    await this.details().getByRole('tab', { name: 'Overview' }).click();
    const panel = this.details().getByRole('tabpanel', { name: 'Overview' });
    await expect(panel).toContainText('Live macOS');
    await expect(panel.locator('dt').filter({ hasText: /^Sequence$/ }).locator('+ dd')).toHaveText(String(fixture.sequence));
    await expect(panel.locator('dt').filter({ hasText: /^Session$/ }).locator('+ dd')).toHaveText(fixture.session_id);
    await expect(panel.locator('dt').filter({ hasText: /^Observed$/ }).locator('+ dd')).toHaveText(new Date(fixture.observed_at_ms).toISOString());
    await this.details().getByRole('tab', { name: 'JSON' }).click();
    await expect.poll(async () => JSON.parse(await this.details().getByRole('tabpanel', { name: 'JSON' }).innerText())).toEqual(fixture);
  }

  async copySelectedEvent() { await this.page.getByRole('button', { name: 'Copy event JSON' }).click(); }
  async shouldCopyExactObservationJson(id: string) {
    await expect.poll(async () => JSON.parse(await this.page.evaluate(() => navigator.clipboard.readText()))).toEqual(this.events.get(id));
  }

  async openWithFilterFixtures() {
    await this.open();
    for (const event of examples) this.emit(event);
    await this.shouldShowAllFilterFixtures();
  }

  async publishApp(name: string, sequence: number) {
    const id = `fixture:${sequence}`;
    this.emit(fixture(id, { kind: 'app_activated', app: { ...mail, name } }));
    await this.waitForDispatch(id);
  }

  async shouldShowAppChoices(names: string[]) {
    await this.page.getByRole('textbox', { name: 'Filter by app' }).click();
    await expect(this.page.getByRole('option')).toHaveText(names);
  }

  async filterBy(filters: Filters) {
    for (const [label, value] of [['Filter by app', filters.app], ['Filter by event type', filters.kind], ['Filter by source', filters.source]] as const) {
      await this.page.getByRole('textbox', { name: label }).click();
      await this.page.getByRole('option', { name: value === 'live_macos' ? 'Live macOS' : value, exact: true }).click();
    }
    await this.searchFor(filters.search);
  }

  async searchFor(text: string) { await this.page.getByRole('textbox', { name: 'Search events' }).fill(text); }
  async shouldShowNoMatches() { await expect(this.page.getByRole('heading', { name: 'No matching events' })).toBeVisible(); }
  async shouldShowNoDetails() { await expect(this.page.getByText('Select an event', { exact: true })).toBeVisible(); }
  async resetFilters() { await this.page.getByRole('button', { name: 'Reset filters' }).click(); }
  async shouldShowAllFilterFixtures() { await this.shouldShowEvents(examples.map(event => event.event_id).reverse()); }
  async pause() { await this.page.getByRole('button', { name: 'Pause stream' }).click(); }
  async publishEvent(id: string) { this.emit(fixture(id, typical)); await this.waitForDispatch(id); }
  async resume() { await this.page.getByRole('button', { name: 'Resume stream' }).click(); }
  async clear() { await this.page.getByRole('button', { name: 'Clear events' }).click(); }
  async shouldShowWaitingForEvents() { await expect(this.page.getByText('Waiting for the next event…')).toBeVisible(); await expect(this.rows()).toHaveCount(0); }
  async shouldShowPausedAndEmpty() { await expect(this.page.getByRole('button', { name: 'Resume stream' })).toBeVisible(); await expect(this.rows()).toHaveCount(0); }

  async publishThroughEvent(lastSequence: number, firstSequence = 2) {
    for (let sequence = firstSequence; sequence <= lastSequence; sequence++) this.emit(fixture(`fixture:${sequence}`, typical));
    await this.waitForDispatch(`fixture:${lastSequence}`);
  }

  async shouldShowNewestEvents(count: number, newest: string, oldest: string) {
    await expect(this.rows()).toHaveCount(count);
    await expect(this.rows().first()).toHaveAccessibleName(`Inspect ${newest}`);
    await expect(this.rows().last()).toHaveAccessibleName(`Inspect ${oldest}`);
  }

  async startRecording() { await this.page.getByRole('button', { name: 'Record', exact: true }).click(); }
  async stopRecording() { await this.page.getByRole('button', { name: 'Stop', exact: true }).click(); }
  async announceStreamGap() { this.send('gap', { missed: 1 }); }
  async publishSelectionAfterMissingEvent() { await this.publishEvent('fixture:3'); }
  async publishOversizedFocusedText() {
    this.emit(fixture('fixture:1', { kind: 'element_focused', app: mail, element: { role: 'AXTextArea', label: null, value: 'é'.repeat(2_100_000) } }));
    await this.waitForDispatch('fixture:1');
  }

  async preparePurchaseHandoff() {
    this.emit(fixture('fixture:5', { ...fileSelection, selection: { state: 'selected', value: 'P-105.txt' } }));
    await this.shouldShowEvents(['fixture:5']);
  }

  async finishPurchaseHandoff() { await this.publishPurchaseDecision('fixture:6', 'triggered', ['fixture:3', 'fixture:6']); }

  private downloadButton() { return this.page.getByRole('button', { name: 'Download', exact: true }); }
  async shouldNotOfferDownload() { await expect(this.downloadButton()).toBeDisabled(); }
  async shouldMarkRecordingIncomplete(reason: string) {
    const status = this.page.getByRole('region', { name: 'Session recording' }).getByRole('status');
    await expect(status).toContainText('Incomplete');
    await expect(status).toContainText(reason);
    await this.shouldNotOfferDownload();
  }

  async shouldDownloadOnlyRecordedSelectionsWithContext() {
    const pending = this.page.waitForEvent('download');
    await this.downloadButton().click();
    const download = await pending;
    expect(download.suggestedFilename()).toMatch(/\.ndjson$/);
    const path = await download.path();
    const lines: unknown[] = (await readFile(path, 'utf8')).trimEnd().split('\n').map(line => JSON.parse(line));
    const recorded = Array.from({ length: 252 }, (_, index) => this.events.get(`fixture:${index + 6}`));
    expect(lines).toEqual([{ ...this.replayContext(this.events.get('fixture:5')!), profiles: this.profiles }, ...recorded]);
  }

  async disconnectStream() { this.response?.destroy(); }
  async shouldShowDisconnected() { await expect(this.page.getByRole('button', { name: 'Reconnect' })).toBeVisible(); }
  async reconnectStream() {
    const previous = this.subscriptions;
    await this.page.getByRole('button', { name: 'Reconnect' }).click();
    await expect.poll(() => this.subscriptions).toBe(previous + 1);
  }

  async shouldShowLive() { await expect(this.page.getByText('Live stream', { exact: true })).toBeVisible(); }
  async shouldDisclosePossibleGap() { await expect(this.page.getByText('Some events may be missing.')).toBeVisible(); }
  async failCapture(reason: string) { this.send('capture_status', { state: 'failed', reason }); }
  async shouldShowCaptureFailure(reason: string) { await expect(this.page.getByRole('alert').getByText(reason)).toBeVisible(); }

  async openWithDeniedPermission() {
    await this.open();
    this.emit(fixture('fixture:1', { kind: 'accessibility_permission', granted: false }));
    await this.shouldShowEvents(['fixture:1']);
  }

  async shouldShowDeniedPermissionWithoutApp() {
    const panel = this.details().getByRole('tabpanel', { name: 'Overview' });
    await expect(panel).toContainText('Denied');
    await expect(panel.locator('dt').filter({ hasText: /^App$/ }).locator('+ dd')).toHaveText('—');
  }
}
