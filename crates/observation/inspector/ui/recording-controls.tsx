import { Badge, Button } from '@mantine/core';
import { IconCircleFilled, IconDownload, IconPlayerStopFilled } from '@tabler/icons-react';
import type { RecordingStatus } from './recording';

export function RecordingControls({ recording, available, purchaseMode, onRecord, onStop, onDownload }: {
  recording: RecordingStatus;
  available: boolean;
  purchaseMode: boolean;
  onRecord(): void;
  onStop(): void;
  onDownload(): void;
}) {
  return <section className="flex flex-wrap items-center gap-x-3 gap-y-2" aria-label="Session recording">
    <div className="flex items-center gap-2">
      {recording.status === 'recording'
        ? <Button size="xs" color="red" variant="light" leftSection={<IconPlayerStopFilled size={12}/>} onClick={onStop}>Stop</Button>
        : <Button size="xs" variant="default" disabled={!available} leftSection={<IconCircleFilled size={10} color="var(--mantine-color-red-7)"/>} onClick={onRecord}>Record</Button>}
      <Button size="xs" variant={recording.status === 'ready' ? 'filled' : 'default'} disabled={recording.status !== 'ready'} leftSection={<IconDownload size={15}/>} onClick={onDownload}>Download</Button>
    </div>
    <div className="flex flex-wrap items-center gap-2 text-xs text-muted" role="status">
      {recording.status === 'idle' && <span>Use fictional data. Nothing is saved automatically.</span>}
      {recording.status === 'recording' && <><Badge color="red" variant="light" size="sm" tt="none">Recording</Badge><span>{recording.count} events</span></>}
      {recording.status === 'ready' && <><Badge color="teal" variant="light" size="sm" tt="none">{purchaseMode ? 'Ready to replay' : 'Ready to download'}</Badge><span>{recording.count} events</span></>}
      {recording.status === 'incomplete' && <><Badge color="yellow" variant="light" size="sm" tt="none">Incomplete</Badge><span>{recording.reason} Record again to download.</span></>}
    </div>
  </section>;
}
