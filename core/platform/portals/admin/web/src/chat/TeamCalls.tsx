import { Card, formatDateTime, ScrollBox, SectionHeader, StatusChip, t, type Tone, useApi, usePortal } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableHead from '@mui/material/TableHead';
import TableRow from '@mui/material/TableRow';
import Typography from '@mui/material/Typography';
import { type Call, chatApi, nameOf, type Overview } from './api.ts';
import { useCalls } from './Call.tsx';
import { Recordings } from './Recordings.tsx';

const TONE: Record<Call['status'], Tone> = { ringing: 'info', live: 'good', ended: 'neutral', missed: 'warn', declined: 'bad' };
const SAID: Record<Call['status'], string> = { ringing: 'Ringing', live: 'Going on', ended: 'Ended', missed: 'Missed', declined: 'Declined' };

/** How long, as minutes and seconds. */
export function length(ms: number): string {
  const s = Math.round(ms / 1000);
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, '0')}`;
}

/** Team calls: the audio and video calls one was in, and calling back. Calls start from a conversation in Team chat. */
export function TeamCalls({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const overview = useApi<Overview>(chatApi(org.slug));
  const me = overview.data?.me ?? '';
  const people = overview.data?.people ?? [];
  const calls = useCalls(me, people, overview.data?.settings.sounds);
  const items = calls.list.data?.items ?? [];
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="Audio and video calls with the people of your organization, browser to browser: the sound and picture never pass through DashApp, unless everyone agrees to a recording of the sound. Start one from a conversation in Team chat." actions={<Button variant="outlined" onClick={calls.chooseDevices}>{t('Microphone, camera and speaker')}</Button>} />
      <Card title="Your calls">
        {calls.list.error && <Typography color="error">{calls.list.error.message}</Typography>}
        {calls.list.data && items.length === 0 && <Typography variant="body2" color="text.secondary">No call yet.</Typography>}
        {items.length > 0 && (
          <ScrollBox label="Your calls">
            <Table size="small" aria-label="Your calls">
              <TableHead><TableRow><TableCell>When</TableCell><TableCell>With</TableCell><TableCell>Kind</TableCell><TableCell>Status</TableCell><TableCell>Length</TableCell><TableCell>{t('Recording')}</TableCell><TableCell /></TableRow></TableHead>
              <TableBody>
                {items.map((c) => (
                  <TableRow key={c.id}>
                    <TableCell>{formatDateTime(c.startedAt)}</TableCell>
                    <TableCell>{c.people.filter((p) => p !== me).map((p) => nameOf(people, p)).join(', ')}</TableCell>
                    <TableCell>{c.video ? 'Video' : 'Audio'}{c.by === me ? ', made by you' : ''}</TableCell>
                    <TableCell><StatusChip label={SAID[c.status]} tone={TONE[c.status]} /></TableCell>
                    <TableCell>{c.durationMs ? length(c.durationMs) : '—'}</TableCell>
                    <TableCell>{c.recordings.length > 0 && <Recordings items={c.recordings} data={overview.data!} onChanged={calls.list.reload} />}</TableCell>
                    <TableCell align="right"><Button size="small" disabled={!!calls.call} onClick={() => void calls.start(c.thread, c.video)}>Call again</Button></TableCell>
                  </TableRow>
                ))}
              </TableBody>
            </Table>
          </ScrollBox>
        )}
      </Card>
      {calls.window}
    </Stack>
  );
}
