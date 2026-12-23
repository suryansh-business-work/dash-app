/**
 * Live transcription: the microphone is recorded in short pieces, each a whole file of its own, sent as soon as it
 * ends; the speech service writes each piece down and the page puts the text together in order while people speak.
 */
import { Form, FormSelect, notifyError, SectionHeader, StatusChip, useApi, usePortal, useSchemaForm, y } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Paper from '@mui/material/Paper';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useEffect, useRef, useState } from 'react';
import { message } from '../common.tsx';
import { clockText, jobsPath, LANGUAGES, sendRecording, type JobList } from './api.ts';
import { STATUS, usePolling } from './Transcription.tsx';

/** One piece of speech, and the longest a live recording runs. */
export const PIECE_MS = 10_000;
export const MAX_MS = 5 * 60_000;
const LANGUAGE_OPTIONS = LANGUAGES.map(([value, label]) => ({ value, label }));
const liveSchema = y.object({ language: y.string().required('Choose a language') });

const canRecord = () => typeof MediaRecorder !== 'undefined' && Boolean(navigator.mediaDevices?.getUserMedia);

export function LiveTranscription({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const [session, setSession] = useState('');
  const [on, setOn] = useState(false);
  const [elapsed, setElapsed] = useState(0);
  const stop = useRef<() => void>(() => undefined);
  const form = useSchemaForm(liveSchema, {
    defaultValues: { language: 'auto' },
    onSubmit: async ({ language }) => {
      let stream: MediaStream;
      try {
        stream = await navigator.mediaDevices.getUserMedia({ audio: true });
      } catch (e) {
        notifyError(`The microphone could not be used: ${message(e)}`);
        return;
      }
      const id = crypto.randomUUID();
      const started = Date.now();
      let part = 0;
      let going = true;
      let timer: ReturnType<typeof setTimeout> | undefined;
      const piece = () => {
        const recorder = new MediaRecorder(stream);
        const chunks: Blob[] = [];
        recorder.ondataavailable = (e) => chunks.push(e.data);
        recorder.onstop = () => {
          part += 1;
          const blob = new Blob(chunks, { type: recorder.mimeType || 'audio/webm' });
          sendRecording(org.slug, blob, { name: `live-${part}.webm`, language, session: id, part: String(part) })
            .catch((e: unknown) => notifyError(`A piece could not be sent: ${message(e)}`));
          setElapsed(Date.now() - started);
          if (going && Date.now() - started < MAX_MS) piece();
          else end();
        };
        recorder.start();
        timer = setTimeout(() => recorder.stop(), PIECE_MS);
        stop.current = () => { going = false; clearTimeout(timer); recorder.stop(); };
      };
      const end = () => {
        for (const t of stream.getTracks()) t.stop();
        stop.current = () => undefined;
        setOn(false);
      };
      setSession(id);
      setElapsed(0);
      setOn(true);
      piece();
    },
  });
  useEffect(() => () => stop.current(), []);
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="Speak, and the speech service in Integrations writes it down a few seconds behind you. Each recording is kept under Transcription." />
      {canRecord() ? (
        <Paper variant="outlined" sx={{ p: 2 }}>
          <Form form={form} label="Live recording">
            <FormSelect name="language" label="Language spoken" options={LANGUAGE_OPTIONS} disabled={on} />
            <Stack direction="row" spacing={1} sx={{ alignItems: 'center' }}>
              {on ? (
                <Button variant="contained" color="error" onClick={() => stop.current()}>Stop</Button>
              ) : (
                <Button type="submit" variant="contained">Start recording</Button>
              )}
              <Typography variant="body2" color="text.secondary">
                {on ? `Recording · ${clockText(elapsed)} sent` : `A recording stops by itself after ${MAX_MS / 60_000} minutes.`}
              </Typography>
            </Stack>
          </Form>
        </Paper>
      ) : (
        <Alert severity="warning">This browser cannot record sound. Use a recent Chrome, Edge, Firefox or Safari, or send a file under Transcription.</Alert>
      )}
      {session && <Heard org={org.slug} session={session} recording={on} />}
    </Stack>
  );
}

/** The pieces of one live recording written down so far, as one text. */
function Heard({ org, session, recording }: Readonly<{ org: string; session: string; recording: boolean }>) {
  const state = useApi<JobList>(`${jobsPath(org)}?session=${session}`);
  const jobs = state.data?.jobs ?? [];
  const waiting = jobs.filter((j) => j.status === 'queued' || j.status === 'transcribing').length;
  usePolling(recording || waiting > 0, state.reload);
  const failed = jobs.filter((j) => j.status === 'failed');
  const text = jobs.filter((j) => j.status === 'completed').map((j) => j.text).filter(Boolean).join(' ');
  return (
    <Paper variant="outlined" sx={{ p: 2 }}>
      <Stack spacing={1}>
        <Stack direction="row" spacing={1} sx={{ alignItems: 'center' }}>
          <Typography variant="subtitle2" sx={{ flexGrow: 1 }}>What was said</Typography>
          {waiting > 0 && <StatusChip label={`${waiting} being written`} tone={STATUS.transcribing[1]} />}
        </Stack>
        {failed.length > 0 && <Alert severity="error">{failed.length} pieces could not be written down: {failed[0]!.error}</Alert>}
        <Typography variant="body1" sx={{ whiteSpace: 'pre-wrap' }} aria-live="polite">{text || 'Nothing yet. Speak, and the words show here.'}</Typography>
      </Stack>
    </Paper>
  );
}
