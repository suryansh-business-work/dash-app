/** Voice notes: recording one in the composer, and playing one with its waveform. */
import { errorMessage, notifyError, t, usePortal } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useEffect, useRef, useState } from 'react';
import { type ChatFile, fileApi } from './api.ts';
import { openMedia, playThrough, readChoice } from './devices.ts';
import { canRecord, clockOf, record, type Recorded, type Recording, soundName } from './recorder.ts';

export const MOST_VOICE_MS = 5 * 60_000;
const SPEEDS = [1, 1.5, 2];
const SHOWN = 32;

/** Bars as high as the sound is loud; those already played are in the main colour. */
function Bars({ peaks, played }: Readonly<{ peaks: number[]; played: number }>) {
  return (
    <Stack direction="row" aria-hidden sx={{ alignItems: 'center', gap: '2px', height: 32, flex: 1, minWidth: 0 }}>
      {peaks.map((p, i) => (
        <Box key={i} sx={{ flex: 1, maxWidth: 4, borderRadius: 1, height: `${Math.max(8, p)}%`, bgcolor: i / peaks.length < played ? 'primary.main' : 'action.disabled' }} />
      ))}
    </Stack>
  );
}

/** Records the microphone and gives the finished note to `onDone`. */
export function VoiceButton({ disabled, onDone }: Readonly<{ disabled: boolean; onDone: (file: File, note: Recorded) => void }>) {
  const [levels, setLevels] = useState<number[] | null>(null);
  const [ms, setMs] = useState(0);
  const running = useRef<Recording | null>(null);
  useEffect(() => () => running.current?.discard(), []);
  if (!canRecord()) return null;
  const start = async () => {
    let stream: MediaStream;
    try {
      stream = await openMedia({ audio: true, video: false });
    } catch (e) {
      notifyError(t('The microphone could not be used: {{why}}', { why: errorMessage(e) }));
      return;
    }
    setLevels([]);
    setMs(0);
    running.current = record(stream, { mostMs: MOST_VOICE_MS, onLevel: (level, now) => { setMs(now); setLevels((all) => [...all!, level].slice(-SHOWN)); } });
    const note = await running.current.done;
    running.current = null;
    stream.getTracks().forEach((track) => track.stop());
    setLevels(null);
    if (note) onDone(new File([note.blob], soundName('voice-note', note.blob.type), { type: note.blob.type }), note);
  };
  if (!levels) return <Button size="small" color="inherit" variant="outlined" disabled={disabled} sx={{ minHeight: 44 }} onClick={() => void start()}>{t('Voice note')}</Button>;
  return (
    <Stack direction="row" role="group" aria-label={t('Recording a voice note')} sx={{ alignItems: 'center', gap: 1, flex: 1, minWidth: 220 }}>
      <Typography variant="body2" color="error">{clockOf(ms / 1000)}</Typography>
      <Bars peaks={levels} played={1} />
      <Button size="small" color="inherit" onClick={() => running.current!.discard()}>{t('Discard')}</Button>
      <Button size="small" variant="contained" onClick={() => running.current!.stop()}>{t('Stop')}</Button>
    </Stack>
  );
}

/** Plays a sound with its waveform: play and pause, a place to jump to, and the speed. */
export function SoundPlayer({ url, name, seconds, peaks }: Readonly<{ url: string; name: string; seconds: number; peaks: number[] }>) {
  const sound = useRef<HTMLAudioElement>(null);
  const [playing, setPlaying] = useState(false);
  const [at, setAt] = useState(0);
  const [speed, setSpeed] = useState(1);
  const toggle = () => {
    if (playing) sound.current!.pause();
    else void playThrough(sound.current!, readChoice().speaker).then(() => sound.current!.play()).catch((e: unknown) => notifyError(errorMessage(e)));
  };
  const faster = () => {
    const next = SPEEDS[(SPEEDS.indexOf(speed) + 1) % SPEEDS.length]!;
    sound.current!.playbackRate = next;
    setSpeed(next);
  };
  return (
    <Stack direction="row" role="group" aria-label={name} sx={{ alignItems: 'center', gap: 1, maxWidth: 360 }}>
      <audio
        ref={sound} src={url} preload="none"
        onPlay={() => setPlaying(true)} onPause={() => setPlaying(false)} onEnded={() => { setPlaying(false); setAt(0); }}
        onTimeUpdate={(e) => setAt(e.currentTarget.currentTime)}
      />
      <Button size="small" variant="outlined" onClick={toggle} sx={{ minWidth: 64 }}>{playing ? t('Pause') : t('Play')}</Button>
      <Box sx={{ position: 'relative', flex: 1, minWidth: 80, display: 'flex' }}>
        <Bars peaks={peaks} played={at / seconds} />
        <Box
          component="input" type="range" min={0} max={seconds} step={0.1} value={at} aria-label={t('Position')}
          onChange={(e: React.ChangeEvent<HTMLInputElement>) => { sound.current!.currentTime = Number(e.target.value); setAt(Number(e.target.value)); }}
          sx={{ position: 'absolute', inset: 0, width: 1, height: 1, m: 0, opacity: 0, cursor: 'pointer', '&:focus-visible': { opacity: 1 } }}
        />
      </Box>
      <Typography variant="caption" color="text.secondary">{clockOf(at || seconds)}</Typography>
      <Button size="small" color="inherit" onClick={faster} aria-label={t('Speed {{n}}', { n: speed })} sx={{ minWidth: 0 }}>{`${speed}×`}</Button>
    </Stack>
  );
}

export function VoiceNote({ file }: Readonly<{ file: ChatFile }>) {
  const { org } = usePortal();
  return <SoundPlayer url={fileApi(org.slug, file.id)} name={t('Voice note')} seconds={file.voice!.seconds} peaks={file.voice!.peaks} />;
}
