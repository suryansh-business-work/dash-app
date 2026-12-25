/**
 * The transcription studio: recordings sent here are written down by the speech service in Integrations, line by
 * line with their times. A finished one can be listened to, corrected and exported as text, SubRip or WebVTT.
 */
import {
  Form, formatDateTime, FormNumber, FormRows, FormSelect, FormSubmit, FormText, notifyError, notifySuccess, SectionHeader, StatusChip, useApi, useConfirm, useParam, usePortal,
  useSchemaForm, type Tone,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import FormHelperText from '@mui/material/FormHelperText';
import MenuItem from '@mui/material/MenuItem';
import Paper from '@mui/material/Paper';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useEffect, useState } from 'react';
import { byteText, Loading, message, Problem, Rows, Stats } from '../common.tsx';
import {
  cancelJob, clockText, deleteJob, FORMATS, jobPath, jobsPath, LANGUAGES, MAX_MB, retryJob, saveLines, sendRecording, type Job, type JobList, type JobStatus,
} from './api.ts';
import { Review } from './Review.tsx';
import { linesSchema, recordingSchema } from './schemas.ts';

/** How often a page looks again while the speech service is still writing. */
export const POLL_MS = 3000;
export const STATUS: Record<JobStatus, [string, Tone]> = {
  queued: ['Waiting', 'neutral'], transcribing: ['Being written', 'info'], completed: ['Done', 'good'], failed: ['Failed', 'bad'], cancelled: ['Cancelled', 'warn'],
};
const working = (s: JobStatus) => s === 'queued' || s === 'transcribing';
const LANGUAGE_OPTIONS = LANGUAGES.map(([value, label]) => ({ value, label }));
const FILTERS = [['', 'All'], ...Object.entries(STATUS).map(([k, [label]]) => [k, label])] as const;

/** Loads `path` again every few seconds while `busy`. */
export function usePolling(busy: boolean, reload: () => void) {
  useEffect(() => {
    if (!busy) return undefined;
    const timer = setInterval(reload, POLL_MS);
    return () => clearInterval(timer);
  }, [busy, reload]);
}

export function Transcription({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const [opened, setOpened] = useParam('job');
  const [status, setStatus] = useState('');
  const list = useApi<JobList>(`${jobsPath(org.slug)}${status ? `?status=${status}` : ''}`);
  usePolling(Boolean(list.data?.jobs.some((j) => working(j.status))), list.reload);
  const counts = list.data?.counts ?? {};
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="Recordings written down by the speech service in Integrations, with the time of every line. Correct them and export them as text or captions." />
      {opened ? (
        <OneJob id={opened} onBack={() => { setOpened(null); list.reload(); }} />
      ) : (
        <>
          <Send onSent={(id) => { list.reload(); setOpened(id); }} />
          <Stats items={[['Done', counts.completed ?? 0], ['Being written', (counts.queued ?? 0) + (counts.transcribing ?? 0)], ['Failed', counts.failed ?? 0], ['Cancelled', counts.cancelled ?? 0]]} />
          <TextField select size="small" label="Show" value={status} onChange={(e) => setStatus(e.target.value)} sx={{ maxWidth: 220 }}>
            {FILTERS.map(([value, label]) => <MenuItem key={value} value={value}>{label}</MenuItem>)}
          </TextField>
          {list.error ? <Problem error={list.error} retry={list.reload} /> : list.data ? (
            <Rows
              label="Transcriptions" head={['Recording', 'Status', 'Length', 'Lines', 'Sent', '']} empty="No recordings yet. Send one above."
              rows={list.data.jobs.map((j) => ({
                key: j.id,
                cells: [
                  j.name, <StatusChip key="s" label={STATUS[j.status][0]} tone={STATUS[j.status][1]} />, j.durationMs ? clockText(j.durationMs) : '—', j.lines,
                  `${formatDateTime(new Date(j.createdAt).toISOString())} · ${j.by}`,
                  <Button key="o" size="small" onClick={() => setOpened(j.id)} aria-label={`Open ${j.name}`}>Open</Button>,
                ],
              }))}
            />
          ) : <Loading />}
        </>
      )}
    </Stack>
  );
}

/** A recording to send, and the language spoken in it. */
function Send({ onSent }: Readonly<{ onSent: (id: string) => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(recordingSchema, {
    defaultValues: { file: undefined as unknown as File, language: 'auto' },
    onSubmit: async ({ file, language }) => {
      const job = await sendRecording(org.slug, file, { name: file.name, language });
      notifySuccess('Recording sent. It is being written down.');
      onSent(job.id);
    },
  });
  const chosen = form.watch('file');
  const wrong = form.formState.errors.file?.message;
  return (
    <Paper variant="outlined" sx={{ p: 2 }}>
      <Form form={form} label="Send a recording">
        <Typography variant="subtitle2">Send a recording</Typography>
        <Typography variant="body2" color="text.secondary">A sound or video file up to {MAX_MB} MB. The speech service listens to it and writes down every line with its time.</Typography>
        <Box>
          <Button component="label" variant="outlined">
            {chosen ? `${chosen.name} (${byteText(chosen.size)})` : 'Choose a file'}
            <input
              hidden type="file" accept="audio/*,video/*" aria-label="Recording"
              onChange={(e) => form.setValue('file', e.target.files![0]!, { shouldValidate: true, shouldDirty: true })}
            />
          </Button>
          {wrong && <FormHelperText error>{wrong}</FormHelperText>}
        </Box>
        <FormSelect name="language" label="Language spoken" options={LANGUAGE_OPTIONS} />
        <FormSubmit sx={{ alignSelf: 'flex-start' }} busyLabel="Sending…">Write it down</FormSubmit>
      </Form>
    </Paper>
  );
}

function OneJob({ id, onBack }: Readonly<{ id: string; onBack: () => void }>) {
  const { org } = usePortal();
  const state = useApi<Job>(jobPath(org.slug, id));
  usePolling(Boolean(state.data && working(state.data.status)), state.reload);
  return (
    <Stack spacing={2}>
      <Box><Button color="inherit" onClick={onBack}>All recordings</Button></Box>
      {state.data ? <JobView job={state.data} reload={state.reload} onGone={onBack} /> : state.error ? <Problem error={state.error} retry={state.reload} /> : <Loading />}
    </Stack>
  );
}

function JobView({ job, reload, onGone }: Readonly<{ job: Job; reload: () => void; onGone: () => void }>) {
  const { org } = usePortal();
  const confirm = useConfirm();
  const path = jobPath(org.slug, job.id);
  const run = async (work: () => Promise<unknown>, done: string) => {
    try {
      await work();
      notifySuccess(done);
      reload();
    } catch (e) {
      notifyError(message(e));
    }
  };
  const remove = async () => {
    if (!(await confirm({ title: `Delete ${job.name}?`, message: 'The recording and its lines are deleted.', destructive: true }))) return;
    try {
      await deleteJob(org.slug, job.id);
      notifySuccess('Transcription deleted.');
      onGone();
    } catch (e) {
      notifyError(message(e));
    }
  };
  const [label, tone] = STATUS[job.status];
  return (
    <Stack spacing={2}>
      <Stack direction="row" spacing={1} sx={{ alignItems: 'center', flexWrap: 'wrap' }}>
        <Typography variant="h6" sx={{ mr: 1 }}>{job.name}</Typography>
        <StatusChip label={label} tone={tone} />
        {job.edited && <StatusChip label="Changed by a person" />}
      </Stack>
      <Typography variant="body2" color="text.secondary">
        {[byteText(job.size), job.heard ? `Language: ${job.heard}` : '', job.durationMs ? `Length ${clockText(job.durationMs)}` : '', job.provider, `Tries: ${job.attempts}`].filter(Boolean).join(' · ')}
      </Typography>
      {job.status === 'failed' && <Alert severity="error">{job.error}</Alert>}
      {working(job.status) && <Alert severity="info">The speech service is writing this down. The page shows the lines when they are ready.</Alert>}
      <Box component="audio" src={`${path}/media`} controls preload="metadata" aria-label="Recording" sx={{ width: '100%', maxWidth: 560 }} />
      <Stack direction="row" spacing={1} sx={{ flexWrap: 'wrap' }}>
        {working(job.status)
          ? <Button variant="outlined" onClick={() => void run(() => cancelJob(org.slug, job.id), 'Stopped.')}>Stop</Button>
          : job.status !== 'completed' && <Button variant="outlined" onClick={() => void run(() => retryJob(org.slug, job.id), 'Writing it down again.')}>Try again</Button>}
        {job.status === 'completed' && FORMATS.map(([format, name]) => (
          <Button key={format} variant="outlined" href={`${path}/export/${format}`} download>{name}</Button>
        ))}
        <Button color="error" onClick={() => void remove()}>Delete</Button>
      </Stack>
      {job.status === 'completed' && <Review key={job.text} id={job.id} />}
      {job.status === 'completed' && <Lines job={job} reload={reload} />}
    </Stack>
  );
}

type Row = { start: number | string; end: number | string; speaker: string; text: string };
const seconds = (ms: number) => String(ms / 1000);
const ms = (s: number | string) => Math.round(Number(s) * 1000);

/** The lines of a finished transcription, to correct one by one. */
function Lines({ job, reload }: Readonly<{ job: Job; reload: () => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(linesSchema, {
    defaultValues: { lines: job.lines.map<Row>((l) => ({ start: seconds(l.start), end: seconds(l.end), speaker: l.speaker ?? '', text: l.text })) },
    onSubmit: async ({ lines }) => {
      await saveLines(org.slug, job.id, lines.map((l) => ({ start: ms(l.start), end: ms(l.end), speaker: l.speaker, text: l.text })));
      notifySuccess('Lines saved.');
      reload();
    },
  });
  const lastEnd = () => Number((form.getValues('lines') as Row[]).at(-1)?.end ?? 0);
  return (
    <Paper variant="outlined" sx={{ p: 2 }}>
      <Stack spacing={2}>
        <Typography variant="subtitle2">What was said</Typography>
        <Typography variant="body2" sx={{ whiteSpace: 'pre-wrap' }}>{job.text || 'Nothing was heard in this recording.'}</Typography>
        <Form form={form} label="Lines">
          <FormRows<Row> name="lines" label="Line" newRow={() => ({ start: lastEnd(), end: lastEnd() + 2, speaker: '', text: '' })} addLabel="Add a line">
            {(nameOf) => (
              <Stack direction={{ xs: 'column', sm: 'row' }} spacing={1}>
                <FormNumber name={nameOf('start')} label="From (seconds)" />
                <FormNumber name={nameOf('end')} label="To (seconds)" />
                <FormText name={nameOf('speaker')} label="Speaker" />
                <Box sx={{ flexGrow: 1 }}><FormText name={nameOf('text')} label="Words" /></Box>
              </Stack>
            )}
          </FormRows>
          <FormSubmit sx={{ alignSelf: 'flex-start' }}>Save lines</FormSubmit>
        </Form>
      </Stack>
    </Paper>
  );
}
