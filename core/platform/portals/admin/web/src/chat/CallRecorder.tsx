/**
 * Recording the sound of a call, only while everyone in it agreed. The browser of who asked mixes its own microphone with
 * what it hears from the others; it waits while somebody joins who did not agree yet, and sends the file when it is over.
 */
import { errorMessage, notifyError, notifySuccess, t, uploadTo, usePortal } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useEffect, useRef } from 'react';
import { type Call, callApi, nameOf, type Person, post, recordingApi } from './api.ts';
import { canRecord, record, type Recorded, type Recording, soundName } from './recorder.ts';

const MOST_MS = 90 * 60_000;
/** Speech stays clear, and 90 minutes stay below what the server takes. */
const BITS = 32_000;

type Running = { id: string; recording: Recording; add: (stream: MediaStream) => void; close: () => void };

function begin(id: string): Running {
  const context = new AudioContext();
  const mix = context.createMediaStreamDestination();
  const heard = new Set<string>();
  return {
    id, recording: record(mix.stream, { mostMs: MOST_MS, bitsPerSecond: BITS }), close: () => void context.close(),
    // A person who shares a screen, or changes the microphone, comes with another track.
    add: (stream) => stream.getTracks().filter((x) => x.kind === 'audio' && !heard.has(x.id)).forEach((x) => {
      heard.add(x.id);
      context.createMediaStreamSource(new MediaStream([x])).connect(mix);
    }),
  };
}

type Sources = { call: Call | null; me: string; mine: () => MediaStream | null; remote: Record<string, MediaStream>; switched: number; onKept: () => void };

/** Runs the recording of `call` when `me` asked for it. */
export function useCallRecorder({ call, me, mine, remote, switched, onKept }: Sources) {
  const { org } = usePortal();
  const running = useRef<Running | null>(null);
  const now = call?.recording;
  const status = now?.by === me && ['on', 'asking'].includes(now.status) ? now.status : 'over';

  const send = async (id: string, sound: Recorded) => {
    const about = new URLSearchParams({ seconds: String(sound.seconds), peaks: sound.peaks.join(',') });
    try {
      await uploadTo(`${recordingApi(org.slug, id, '/file')}?${about.toString()}`, new File([sound.blob], soundName('call', sound.blob.type), { type: sound.blob.type }));
      notifySuccess(t('The recording is kept. Find it in Team calls.'));
      onKept();
    } catch (e) {
      notifyError(t('The recording could not be kept: {{why}}', { why: errorMessage(e) }));
    }
  };

  const start = (id: string, callId: string) => {
    const r = begin(id);
    running.current = r;
    void r.recording.done.then(async (sound) => {
      r.close();
      // It ended by itself, after the longest time: the others see that it is over.
      if (running.current === r) await post(callApi(org.slug, callId, '/recording'), { action: 'stop' }).catch(Boolean);
      await send(id, sound!);
    });
  };

  const finish = () => {
    const r = running.current;
    running.current = null;
    r?.recording.stop();
  };

  useEffect(() => {
    if (status === 'over' || running.current?.id !== now!.id) finish();
    if (status === 'on' && !running.current) start(now!.id, call!.id);
    running.current?.recording[status === 'on' ? 'resume' : 'pause']();
  }, [status, now?.id]);
  useEffect(() => { [mine(), ...Object.values(remote)].forEach((s) => s && running.current?.add(s)); }, [status, remote, switched]);
  // Leaving the page ends it; what was recorded is still sent.
  useEffect(() => finish, []);
}

/** What the people of a call see of a recording: the question, that it runs, and stopping it. */
export function RecordingBar({ call, me, people }: Readonly<{ call: Call; me: string; people: Person[] }>) {
  const { org } = usePortal();
  const act = (action: string) => void post(callApi(org.slug, call.id, '/recording'), { action }).catch((e: unknown) => notifyError(errorMessage(e)));
  const r = call.recording;
  if (!r || !['on', 'asking'].includes(r.status)) {
    return (
      <>
        {r?.status === 'refused' && <Typography variant="body2" aria-live="polite">{t('{{who}} does not want to be recorded. Nothing is recorded now.', { who: nameOf(people, r.refusedBy!) })}</Typography>}
        {canRecord() && <Button size="small" sx={{ alignSelf: 'flex-start' }} onClick={() => act('ask')}>{t('Ask to record the sound')}</Button>}
      </>
    );
  }
  const asked = !r.agreed.includes(me);
  const waiting = call.joined.filter((p) => !r.agreed.includes(p)).map((p) => nameOf(people, p)).join(', ');
  return (
    <Stack role="group" aria-label={t('Recording')} spacing={1} sx={{ p: 1, border: 1, borderColor: r.status === 'on' ? 'error.main' : 'warning.main', borderRadius: 1 }}>
      <Typography variant="body2" aria-live="polite">
        {r.status === 'on' && t('The sound of this call is being recorded.')}
        {r.status === 'asking' && asked && t('{{who}} wants to record the sound of this call. The people who agree can hear it later for 400 days, and the speech service connected in Integrations writes down what is said.', { who: nameOf(people, r.by) })}
        {r.status === 'asking' && !asked && t('Nothing is recorded until everyone agrees. Waiting for {{who}}.', { who: waiting })}
      </Typography>
      <Stack direction="row" sx={{ gap: 1 }}>
        {asked && <Button size="small" variant="contained" onClick={() => act('agree')}>{t('I agree')}</Button>}
        {asked && <Button size="small" onClick={() => act('refuse')}>{t('Do not record me')}</Button>}
        {!asked && <Button size="small" color="error" onClick={() => act('stop')}>{r.status === 'on' ? t('Stop recording') : t('Do not record after all')}</Button>}
      </Stack>
    </Stack>
  );
}
