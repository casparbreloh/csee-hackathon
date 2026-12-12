import { test } from '@playwright/test';
import { TraceDriver } from './support/trace-driver';

let trace: TraceDriver;
test.beforeEach(({ page, context }) => { trace = new TraceDriver(page, context); });
test.afterEach(async () => { await trace.dispose(); });

test('opens a header-only recording inside the existing Inspector', async () => {
  await trace.open();
  await trace.openTraceTab();
  await trace.openHeaderOnlyFile();
  await trace.shouldShowIncomplete();
  await trace.shouldShowNoAttempts();
});

test('shows newest attempts first and scrolls the history without moving the Inspector controls', async () => {
  await trace.open();
  await trace.openTraceTab();
  await trace.openLongRecording();

  await trace.shouldShowLatestAttemptWithoutScrolling();
  await trace.scrollToOldestAttempt();
  await trace.shouldKeepInspectorControlsVisible();
});

test('inspects an interrupted run served by the Inspector after Carry quits', async () => {
  await trace.open('saved-trace');
  await trace.shouldShowIncomplete();
  await trace.shouldShowNoAttempts();
});

test('shows a completed recording gap without calling the recording incomplete', async () => {
  await trace.open();
  await trace.openTraceTab();
  await trace.openCompleteFileWithGap();
  await trace.shouldShowGap();
  await trace.shouldNotShowIncomplete();
});

test('keeps the readable prefix of an interrupted write', async () => {
  await trace.open();
  await trace.openTraceTab();
  await trace.openTruncatedFile();
  await trace.shouldShowIncomplete();
  await trace.selectAttempt();
  await trace.shouldShowWorkflowGraph();
});

test('updates the live outcome only after every effect is verified and survives disconnection', async () => {
  await trace.open('live-trace');
  await trace.shouldShowConnected();
  trace.startAttempt();
  await trace.shouldUseCompactTimelineText();
  await trace.shouldShowOutcome('Accepted');
  trace.readBackSecondEffect();
  await trace.shouldShowReadBacks(2);
  await trace.shouldShowOutcome('Accepted');
  trace.finishAttempt();
  await trace.shouldShowOutcome('Verified');
  trace.disconnect();
  await trace.shouldShowDisconnected();
  await trace.selectAttempt();
  await trace.shouldShowWorkflowGraph();
  await trace.shouldShowMatchDetails();
});

test('switches between live Events and Carry Trace with the same observation IDs', async () => {
  await trace.open('live-trace');
  await trace.shouldShowConnected();
  await trace.publishLiveEvidence();
  trace.startAttempt();

  await trace.selectAttempt();
  await trace.shouldShowWorkflowGraph();
  await trace.inspectEvidence();
  await trace.shouldShowOriginalObservation();
  await trace.dismissEvidence();
  await trace.shouldShowLiveEvidenceInEvents();

  await trace.openTraceTab();
  await trace.shouldShowMatchDetails();
});

test('follows evidence from the matching local inputs file', async () => {
  await trace.open();
  await trace.openTraceTab();
  await trace.openCompletedWorkflowFile();
  await trace.openInputsFile('unrelated-run');
  await trace.shouldRejectWrongRun();
  await trace.openInputsFile();
  await trace.selectAttempt();
  await trace.shouldShowWorkflowGraph();
  await trace.inspectEvidence();
  await trace.shouldShowOriginalObservation();
});

test('browses input observations even if a run never recorded an attempt', async () => {
  await trace.open();
  await trace.openTraceTab();
  await trace.openHeaderOnlyFile();
  await trace.openInputsFile();
  await trace.browseInputs();
  await trace.pickNumbersObservation();
  await trace.shouldShowOriginalObservation();
});

test('shows the same lifecycle for an attempt proposed by learning', async () => {
  await trace.open();
  await trace.openTraceTab();
  await trace.openLearnedFile();
  await trace.openLearnedInputs();
  await trace.selectAttempt();
  await trace.shouldShowLearnedGraph();
  await trace.inspectLearningDemonstration();
});

test('watches workflow and learning inputs concurrently without creating attempts', async () => {
  await trace.open('live-trace');
  await trace.shouldShowConnected();
  trace.publishConcurrentWatches();
  await trace.shouldShowConcurrentWatches();
  await trace.shouldShowNoAttempts();
  trace.clearWorkflowWatch();
  await trace.shouldOnlyWatchLearning();
});
