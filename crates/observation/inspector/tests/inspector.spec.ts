import { test } from '@playwright/test';
import { InspectorDriver } from './support/inspector-driver';

let inspector: InspectorDriver;
test.beforeEach(({ page, context }) => { inspector = new InspectorDriver(page, context); });
test.afterEach(async () => { await inspector.dispose(); });

test('new events use delivery order and do not move the selection', async () => {
  await inspector.openWithEvents(['fixture:1', 'fixture:2']);
  await inspector.selectEvent('fixture:1');

  await inspector.publishNextEventWithEarlierTimestamp('fixture:3');

  await inspector.shouldShowEvents(['fixture:3', 'fixture:2', 'fixture:1']);
  await inspector.shouldShowDetails('fixture:1');
  await inspector.shouldShowMatchingOverviewAndJson('fixture:1');
  await inspector.copySelectedEvent();
  await inspector.shouldCopyExactObservationJson('fixture:1');
});

test('combined filters hide unmatched events and reset restores the buffer', async () => {
  await inspector.openWithFilterFixtures();
  await inspector.selectEvent('fixture:4');

  await inspector.filterBy({ app: 'Mail', kind: 'element_focused', source: 'live_macos', search: 'INV-118' });

  await inspector.shouldShowEvents(['fixture:4']);
  await inspector.searchFor('not present');
  await inspector.shouldShowNoMatches();
  await inspector.shouldShowNoDetails();

  await inspector.resetFilters();

  await inspector.shouldShowAllFilterFixtures();
  await inspector.shouldShowDetails('fixture:4');
});

test('pause freezes the view while capture continues and resume reveals arrivals', async () => {
  await inspector.openWithEvents(['fixture:1']);
  await inspector.pause();

  await inspector.publishEvent('fixture:2');

  await inspector.shouldShowEvents(['fixture:1']);

  await inspector.resume();

  await inspector.shouldShowEvents(['fixture:2', 'fixture:1']);
});

test('clear empties the local buffer without interrupting capture', async () => {
  await inspector.openWithEvents(['fixture:1']);
  await inspector.selectEvent('fixture:1');

  await inspector.clear();

  await inspector.shouldShowWaitingForEvents();
  await inspector.shouldShowNoDetails();

  await inspector.publishEvent('fixture:2');

  await inspector.shouldShowEvents(['fixture:2']);
});

test('clear while paused removes visible and pending events without resuming', async () => {
  await inspector.openWithEvents(['fixture:1']);
  await inspector.pause();
  await inspector.publishEvent('fixture:2');

  await inspector.clear();

  await inspector.shouldShowPausedAndEmpty();

  await inspector.resume();

  await inspector.shouldShowWaitingForEvents();
});

test('resume retains only the newest 250 arrivals and clears an evicted selection', async () => {
  await inspector.openWithEvents(['fixture:1']);
  await inspector.selectEvent('fixture:1');
  await inspector.pause();

  await inspector.publishThroughEvent(251);
  await inspector.resume();

  await inspector.shouldShowNewestEvents(250, 'fixture:251', 'fixture:2');
  await inspector.shouldShowNoDetails();
});

test('disconnect preserves events and reconnect discloses missing history', async () => {
  await inspector.openWithEvents(['fixture:1']);
  await inspector.selectEvent('fixture:1');

  await inspector.disconnectStream();

  await inspector.shouldShowDisconnected();
  await inspector.shouldShowEvents(['fixture:1']);
  await inspector.shouldShowDetails('fixture:1');

  await inspector.reconnectStream();
  await inspector.publishEvent('fixture:3');

  await inspector.shouldShowLive();
  await inspector.shouldShowEvents(['fixture:3', 'fixture:1']);
  await inspector.shouldDisclosePossibleGap();
});

test('capture failure is visible even while the HTTP connection remains healthy', async () => {
  await inspector.openWithEvents(['fixture:1']);

  await inspector.failCapture('Native capture helper exited');

  await inspector.shouldShowCaptureFailure('Native capture helper exited');
  await inspector.shouldShowEvents(['fixture:1']);
});

test('permission events have inspectable details without invented app metadata', async () => {
  await inspector.openWithDeniedPermission();

  await inspector.selectEvent('fixture:1');

  await inspector.shouldShowDeniedPermissionWithoutApp();
  await inspector.shouldShowMatchingOverviewAndJson('fixture:1');
});
