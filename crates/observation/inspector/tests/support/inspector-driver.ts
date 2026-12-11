import { expect, type BrowserContext, type Page } from '@playwright/test';
import { createServer, type Server, type ServerResponse } from 'node:http';
import { readFile } from 'node:fs/promises';
import { resolve, sep } from 'node:path';

const mail = { pid: 10, bundle_id: 'com.example.mail', name: 'Mail' };
const invoices = { pid: 20, bundle_id: 'com.example.invoices', name: 'Invoices' };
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
  private events = new Map<string, ReturnType<typeof fixture>>();
  constructor(private page: Page, private context: BrowserContext) {}

  private async open() {
    const dist = resolve('dist');
    const server = createServer(async (req, res) => {
      if (req.url === '/api/events') {
        this.subscriptions++;
        this.response = res;
        res.writeHead(200, { 'Content-Type': 'text/event-stream', 'Cache-Control': 'no-store' });
        this.send('capture_status', { state: 'running' });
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
        }
      };
    });
    await this.page.goto(url);
    await this.shouldShowLive();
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
    this.send('observation', event);
  }

  private async waitForDispatch(id: string) {
    await expect(this.page.locator('html')).toHaveAttribute('data-last-fixture-event', id);
  }

  async openWithEvents(ids: string[]) {
    await this.open();
    for (const id of ids) await this.publishEvent(id);
    await this.shouldShowEvents([...ids].reverse());
  }

  async selectEvent(id: string) { await this.page.getByRole('button', { name: `Inspect ${id}`, exact: true }).click(); }
  async publishNextEventWithEarlierTimestamp(id: string) {
    this.emit(fixture(id, typical, 1_699_999_999_999));
    await this.waitForDispatch(id);
  }

  private rows() { return this.page.getByRole('table').getByRole('button', { name: /^Inspect / }); }

  async shouldShowEvents(ids: string[]) {
    await expect(this.rows()).toHaveCount(ids.length);
    for (const [index, id] of ids.entries()) await expect(this.rows().nth(index)).toHaveAccessibleName(`Inspect ${id}`);
  }

  async shouldShowDetails(id: string) { await expect(this.page.getByRole('complementary', { name: 'Event details' }).getByText(id, { exact: true })).toBeVisible(); }
  async shouldShowMatchingOverviewAndJson(id: string) {
    const fixture = this.events.get(id);
    if (!fixture) throw new Error(`Unknown fixture: ${id}`);
    await this.page.getByRole('tab', { name: 'Overview' }).click();
    const panel = this.page.getByRole('tabpanel');
    await expect(panel).toContainText('Live macOS');
    await expect(panel.locator('dt').filter({ hasText: /^Sequence$/ }).locator('+ dd')).toHaveText(String(fixture.sequence));
    await expect(panel.locator('dt').filter({ hasText: /^Session$/ }).locator('+ dd')).toHaveText(fixture.session_id);
    await expect(panel.locator('dt').filter({ hasText: /^Observed$/ }).locator('+ dd')).toHaveText(new Date(fixture.observed_at_ms).toISOString());
    await this.page.getByRole('tab', { name: 'JSON' }).click();
    await expect.poll(async () => JSON.parse(await this.page.getByRole('tabpanel').innerText())).toEqual(fixture);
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

  async publishThroughEvent(lastSequence: number) {
    for (let sequence = 2; sequence <= lastSequence; sequence++) this.emit(fixture(`fixture:${sequence}`, typical));
    await this.waitForDispatch(`fixture:${lastSequence}`);
  }

  async shouldShowNewestEvents(count: number, newest: string, oldest: string) {
    await expect(this.rows()).toHaveCount(count);
    await expect(this.rows().first()).toHaveAccessibleName(`Inspect ${newest}`);
    await expect(this.rows().last()).toHaveAccessibleName(`Inspect ${oldest}`);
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
    const panel = this.page.getByRole('tabpanel');
    await expect(panel).toContainText('Denied');
    await expect(panel.locator('dt').filter({ hasText: /^App$/ }).locator('+ dd')).toHaveText('—');
  }
}
