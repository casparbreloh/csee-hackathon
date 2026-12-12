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

test('switching to Carry Trace and back keeps the observation filters and selection', async () => {
  await inspector.openWithFilterFixtures();
  await inspector.searchFor('INV-118');
  await inspector.selectEvent('fixture:4');

  await inspector.switchView('Carry Trace');
  await inspector.switchView('Events');

  await inspector.shouldShowEvents(['fixture:4', 'fixture:3', 'fixture:2']);
  await inspector.shouldShowDetails('fixture:4');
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

test('app choices are alphabetical regardless of capitalization', async () => {
  await inspector.open();
  await inspector.publishApp('Zulu', 1);
  await inspector.publishApp('alpha', 2);

  await inspector.shouldShowAppChoices(['alpha', 'Zulu']);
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

test('purchase mode is announced before any purchase observations arrive', async () => {
  await inspector.open(true);

  await inspector.shouldShowPurchaseMode(true);
  await inspector.shouldShowWaitingForEvents();
});

test('a configured workflow starts only when a request is bound and links to matching evidence', async () => {
  await inspector.open(true);
  await inspector.publishUnrelatedActivity('fixture:1');

  await inspector.shouldShowWorkflowStep('Watching for a match');

  await inspector.bindWorkflowRequest('fixture:2', 'P-104');
  await inspector.shouldShowWorkflowStep('Waiting for the matching file');

  await inspector.publishPurchaseDecision('fixture:3', 'triggered', ['fixture:2', 'fixture:3']);
  await inspector.shouldShowWorkflowStep('Candidate ready');
  await inspector.followWorkflowEvidence('fixture:2');

  await inspector.shouldFocusSelectedRow('fixture:2');
});

test('named-signal replay renders an in-flight decision without inventing capture events', async () => {
  await inspector.open(false, true);

  await inspector.publishWorkflowProgress('Checking review evidence', 'pending');
  await inspector.shouldShowWorkflowStep('Checking review evidence');

  await inspector.publishWorkflowProgress('Decision timed out', 'held');
  await inspector.shouldShowWorkflowStep('Decision timed out');
  await inspector.shouldExplainUnavailableCapture();
});

test('ordinary selection changes remain inspectable without purchase mode', async () => {
  await inspector.open();
  await inspector.publishSelection('fixture:1');
  await inspector.publishSelection('fixture:2', { state: 'empty' }, null);
  await inspector.publishSelection('fixture:3', { state: 'unknown' });

  await inspector.shouldShowEvents(['fixture:3', 'fixture:2', 'fixture:1']);
  await inspector.shouldShowPurchaseMode(false);
  await inspector.selectEvent('fixture:1');
  await inspector.shouldShowSelection('Selected', 'P-104', 'Carry Observation Requests');
  await inspector.selectEvent('fixture:2');
  await inspector.shouldShowSelection('Empty', '—', '—');
  await inspector.selectEvent('fixture:3');
  await inspector.shouldShowSelection('Unknown', '—', 'Carry Observation Requests');
});

test('malformed selection observations disclose a possible gap without entering the buffer', async () => {
  await inspector.open();
  await inspector.publishSelection('fixture:1', { state: 'selected', value: 104 });
  await inspector.publishSelection('fixture:2', { state: 'empty', value: 'P-104' });
  await inspector.publishSelection('fixture:3', { state: 'indeterminate' });
  await inspector.publishSelection('fixture:4', { state: 'selected' });

  await inspector.shouldDisclosePossibleGap();
  await inspector.shouldShowWaitingForEvents();
});

test('a held purchase decision shows its mismatch without decorating JSON', async () => {
  await inspector.open(true);
  await inspector.publishSelection('fixture:1');
  await inspector.publishPurchaseDecision('fixture:2', 'held', ['fixture:1'], 'id_mismatch');

  await inspector.shouldShowEvents(['fixture:2', 'fixture:1']);
  await inspector.selectEvent('fixture:2');
  await inspector.shouldShowDecision('fixture:2', 'Held', 'Request and file IDs differ');
  await inspector.shouldShowExactObservationJson('fixture:2');
});

test('purchase evidence focuses a visible row without clearing filters', async () => {
  await inspector.open(true);
  await inspector.publishSelection('fixture:1');
  await inspector.publishPurchaseDecision('fixture:2', 'triggered', ['fixture:1', 'fixture:2']);
  await inspector.searchFor('P-104');
  await inspector.selectEvent('fixture:2');
  await inspector.shouldShowDecision('fixture:2', 'Triggered', 'Request and file IDs match');
  await inspector.shouldLabelPurchaseEvidence();

  await inspector.followEvidence('fixture:2');
  await inspector.shouldFocusSelectedRow('fixture:2');
  await inspector.followEvidence('fixture:1');
  await inspector.shouldFocusSelectedRow('fixture:1');
  await inspector.shouldSearchFor('P-104');
});

test('purchase evidence clears filters hiding a buffered row but never links to a missing row', async () => {
  await inspector.open(true);
  await inspector.publishSelection('fixture:1');
  await inspector.publishPurchaseDecision('fixture:2', 'triggered', ['fixture:1', 'fixture:99']);
  await inspector.searchFor('P-104.txt');
  await inspector.shouldShowEvents(['fixture:2']);
  await inspector.selectEvent('fixture:2');

  await inspector.shouldShowUnavailableEvidence('fixture:99');
  await inspector.followEvidence('fixture:1');
  await inspector.shouldFocusSelectedRow('fixture:1');
  await inspector.shouldSearchFor('');
  await inspector.shouldShowEvents(['fixture:2', 'fixture:1']);
});

test('a purchase recording downloads original rows and context independently of the timeline', async () => {
  await inspector.open(true);
  await inspector.shouldNotOfferDownload();
  await inspector.preparePurchaseHandoff();

  await inspector.startRecording();
  await inspector.pause();
  await inspector.searchFor('not present');
  await inspector.clear();
  await inspector.finishPurchaseHandoff();
  await inspector.publishThroughEvent(257, 7);
  await inspector.shouldShowPausedAndEmpty();
  await inspector.shouldNotOfferDownload();
  await inspector.stopRecording();
  await inspector.publishEvent('fixture:258');

  await inspector.shouldDownloadOnlyRecordedSelectionsWithContext();
});

test('a gap prevents downloading the partial recording', async () => {
  await inspector.openWithEvents(['fixture:1']);
  await inspector.startRecording();
  await inspector.publishEvent('fixture:2');

  await inspector.announceStreamGap();

  await inspector.shouldMarkRecordingIncomplete('Events were missed.');
});

test('an unannounced sequence gap prevents downloading the partial recording', async () => {
  await inspector.openWithEvents(['fixture:1']);
  await inspector.startRecording();

  await inspector.publishSelectionAfterMissingEvent();

  await inspector.shouldMarkRecordingIncomplete('Events were missed.');
});

test('a recording gap does not hide the workflow hold', async () => {
  await inspector.open(true);
  await inspector.publishSelection('fixture:1');
  await inspector.startRecording();

  await inspector.publishPurchaseDecision('fixture:3', 'held', ['fixture:1'], 'stream_gap');

  await inspector.shouldMarkRecordingIncomplete('Events were missed.');
  await inspector.shouldShowWorkflowStep('Stream gap');
});

test('a recording that exceeds the byte limit cannot be downloaded', async () => {
  await inspector.open();
  await inspector.startRecording();

  await inspector.publishOversizedFocusedText();

  await inspector.shouldMarkRecordingIncomplete('Recording limit reached.');
});

test('a disconnect ends recording without offering an export', async () => {
  await inspector.open();
  await inspector.startRecording();
  await inspector.publishEvent('fixture:1');

  await inspector.disconnectStream();

  await inspector.shouldMarkRecordingIncomplete('Stream disconnected.');
});

test('paused purchase diagnostics use the visible snapshot, including evidence later evicted from the live buffer', async () => {
  await inspector.open(true);
  await inspector.publishSelection('fixture:1');
  await inspector.pause();
  await inspector.publishPurchaseDecision('fixture:2', 'triggered', ['fixture:1', 'fixture:2']);
  await inspector.shouldShowEvents(['fixture:1']);
  await inspector.resume();
  await inspector.selectEvent('fixture:2');
  await inspector.shouldShowDecision('fixture:2', 'Triggered', 'Request and file IDs match');

  await inspector.pause();
  await inspector.publishThroughEvent(251, 3);
  await inspector.followEvidence('fixture:1');
  await inspector.shouldFocusSelectedRow('fixture:1');
  await inspector.resume();
  await inspector.shouldShowNoDetails();
  await inspector.selectEvent('fixture:2');
  await inspector.shouldShowUnavailableEvidence('fixture:1');

  await inspector.pause();
  await inspector.publishPurchaseDecision('fixture:252', 'held', ['fixture:1'], 'expired_request');
  await inspector.clear();
  await inspector.shouldShowPausedAndEmpty();
  await inspector.resume();
  await inspector.shouldShowWaitingForEvents();
  await inspector.shouldShowPurchaseMode(true);
});
