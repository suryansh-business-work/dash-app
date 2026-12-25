/** The recordings of a call for the people who agreed to them: hearing one, reading what was said, deleting it. */
import { errorMessage, notifyError, notifySuccess, request, t, useApi, useConfirm, usePortal } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { Viewer } from '../Viewer.tsx';
import { type CallRecording, nameOf, type Overview, post, recordingApi } from './api.ts';
import { clockOf } from './recorder.ts';
import { copyText } from './Selection.tsx';
import { SoundPlayer } from './Voice.tsx';

type Line = { at: number; text: string; speaker: string };
const lineOf = (l: Line) => `[${clockOf(l.at / 1000)}] ${l.speaker ? `${t('Speaker {{n}}', { n: l.speaker })}: ` : ''}${l.text}`;

function Said({ recording, onClose }: Readonly<{ recording: CallRecording; onClose: () => void }>) {
  const { org } = usePortal();
  const one = useApi<CallRecording & { lines: Line[] }>(recordingApi(org.slug, recording.id));
  const lines = one.data?.lines ?? [];
  return (
    <Viewer title={t('What was said')} maxWidth="md" onClose={onClose}>
      <Typography variant="body2" color="text.secondary">{t('Written down by a machine: names and numbers may be wrong.')}</Typography>
      {one.error && <Typography color="error">{one.error.message}</Typography>}
      {one.data && lines.length === 0 && <Typography variant="body2" color="text.secondary">{t('Nobody said anything that could be written down.')}</Typography>}
      {lines.map((l, i) => <Typography key={i} variant="body2" sx={{ overflowWrap: 'anywhere' }}>{lineOf(l)}</Typography>)}
      {lines.length > 0 && <Button size="small" sx={{ alignSelf: 'flex-start' }} onClick={() => void copyText(lines.map(lineOf).join('\n'))}>{t('Copy the words')}</Button>}
    </Viewer>
  );
}

function One({ r, data, onChanged }: Readonly<{ r: CallRecording; data: Overview; onChanged: () => void }>) {
  const { org } = usePortal();
  const confirm = useConfirm();
  const [reading, setReading] = useState(false);
  const run = async (work: () => Promise<unknown>) => {
    await work().catch((e: unknown) => notifyError(errorMessage(e)));
    onChanged();
  };
  const remove = async () => {
    if (!(await confirm({ title: t('Delete this recording?'), message: t('The sound and the words are gone for everyone in the call.'), confirmLabel: t('Delete'), destructive: true }))) return;
    await run(async () => {
      await request(recordingApi(org.slug, r.id), { method: 'DELETE' });
      notifySuccess(t('Recording deleted.'));
    });
  };
  if (r.deletedBy) return <Typography variant="body2" color="text.secondary">{t('Recording deleted by {{who}}', { who: nameOf(data.people, r.deletedBy) })}</Typography>;
  return (
    <Stack spacing={0.5}>
      <SoundPlayer url={recordingApi(org.slug, r.id, '/sound')} name={t('Recording')} seconds={r.seconds} peaks={r.peaks} />
      <Stack direction="row" sx={{ gap: 1, alignItems: 'center', flexWrap: 'wrap' }}>
        {r.words === 'writing' && <Typography variant="caption" color="text.secondary">{t('What was said is being written down…')}</Typography>}
        {r.words === 'done' && <Button size="small" onClick={() => setReading(true)}>{t('What was said')}</Button>}
        {r.words === 'failed' && <Typography variant="caption" color="error">{t('Not written down: {{why}}', { why: r.why })}</Typography>}
        {r.words === 'failed' && <Button size="small" onClick={() => void run(() => post(recordingApi(org.slug, r.id, '/words')))}>{t('Try again')}</Button>}
        {(r.by === data.me || data.manages) && <Button size="small" color="error" onClick={() => void remove()}>{t('Delete')}</Button>}
      </Stack>
      {reading && <Said recording={r} onClose={() => setReading(false)} />}
    </Stack>
  );
}

export function Recordings({ items, data, onChanged }: Readonly<{ items: CallRecording[]; data: Overview; onChanged: () => void }>) {
  return <Stack spacing={1}>{items.map((r) => <One key={r.id} r={r} data={data} onChanged={onChanged} />)}</Stack>;
}
