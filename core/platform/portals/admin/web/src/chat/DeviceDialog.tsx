/** Choosing and trying the microphone, the camera and the speaker, before a call or during one. */
import { errorMessage, FormDialog, notifyError, t } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import LinearProgress from '@mui/material/LinearProgress';
import MenuItem from '@mui/material/MenuItem';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useEffect, useRef, useState, type ReactNode } from 'react';
import { type Choice, type Devices, keepChoice, listDevices, openMedia, playThrough, readChoice } from './devices.ts';
import { meter } from './recorder.ts';

const NO_DEVICES: Devices = { microphone: [], camera: [], speaker: [] };
const LOOK_MS = 100;
const TONE_MS = 800;

function Pick({ label, value, devices, onChange, children }: Readonly<{ label: string; value: string; devices: Devices['speaker']; onChange: (id: string) => void; children: ReactNode }>) {
  // A device that is unplugged now stays chosen: it is used again when it is back.
  const missing = value && !devices.some((d) => d.id === value);
  return (
    <Stack spacing={1}>
      <TextField select size="small" fullWidth label={label} value={value} onChange={(e) => onChange(e.target.value)} slotProps={{ select: { displayEmpty: true }, inputLabel: { shrink: true } }}>
        <MenuItem value="">{t('The browser’s own choice')}</MenuItem>
        {devices.map((d, i) => <MenuItem key={d.id} value={d.id}>{d.label || t('Device {{n}}', { n: i + 1 })}</MenuItem>)}
        {missing && <MenuItem value={value}>{t('Chosen before, not plugged in')}</MenuItem>}
      </TextField>
      {children}
    </Stack>
  );
}

/** What is being tried; it ends when something else is, when a device changes and when the window closes. */
type Trial = { kind: 'microphone'; level: number } | { kind: 'camera'; stream: MediaStream } | { kind: 'speaker' } | null;

export function DeviceDialog({ onClose, onChanged }: Readonly<{ onClose: () => void; onChanged?: (kind: keyof Choice) => void }>) {
  const [choice, setChoice] = useState(readChoice);
  const [devices, setDevices] = useState(NO_DEVICES);
  const [trial, setTrial] = useState<Trial>(null);
  const end = useRef<() => void>(() => undefined);
  const look = () => listDevices().then(setDevices).catch((e: unknown) => notifyError(errorMessage(e)));
  const gone = useRef(false);
  useEffect(() => {
    gone.current = false;
    void look();
    return () => { gone.current = true; end.current(); };
  }, []);
  const stop = () => {
    end.current();
    end.current = () => undefined;
    setTrial(null);
  };
  const choose = (kind: keyof Choice) => (id: string) => {
    stop();
    const next = { ...choice, [kind]: id };
    keepChoice(next);
    setChoice(next);
    onChanged?.(kind);
  };
  const tryOut = async (run: () => Promise<void>) => {
    stop();
    try {
      await run();
      // The names are told now that the browser was asked.
      void look();
    } catch (e) {
      notifyError(errorMessage(e));
    }
  };
  /** The window may be closed before the browser's question is answered: nothing may stay on then. */
  const listen = async (what: { audio: boolean; video: boolean }) => {
    const stream = await openMedia(what);
    if (!gone.current) return stream;
    stream.getTracks().forEach((x) => x.stop());
    return null;
  };
  const hear = async () => {
    const stream = await listen({ audio: true, video: false });
    if (!stream) return;
    const loud = meter(stream);
    const timer = setInterval(() => setTrial({ kind: 'microphone', level: loud.level() }), LOOK_MS);
    end.current = () => { clearInterval(timer); loud.close(); stream.getTracks().forEach((x) => x.stop()); };
    setTrial({ kind: 'microphone', level: 0 });
  };
  const see = async () => {
    const stream = await listen({ audio: false, video: true });
    if (!stream) return;
    end.current = () => stream.getTracks().forEach((x) => x.stop());
    setTrial({ kind: 'camera', stream });
  };
  const play = async () => {
    const context = new AudioContext();
    const out = context.createMediaStreamDestination();
    const tone = context.createOscillator();
    const quiet = context.createGain();
    quiet.gain.value = 0.2;
    tone.frequency.value = 440;
    tone.connect(quiet).connect(out);
    const sound = new Audio();
    sound.srcObject = out.stream;
    const timer = setTimeout(stop, TONE_MS);
    end.current = () => { clearTimeout(timer); sound.pause(); void context.close(); };
    setTrial({ kind: 'speaker' });
    await playThrough(sound, choice.speaker);
    tone.start();
    await sound.play();
  };
  const button = (kind: keyof Choice, label: string, run: () => Promise<void>) => (trial?.kind === kind
    ? <Button size="small" onClick={stop}>{t('Stop the test')}</Button>
    : <Button size="small" onClick={() => void tryOut(run)}>{label}</Button>);
  return (
    <FormDialog title={t('Microphone, camera and speaker')} submitLabel={t('Close')} onSubmit={async () => onClose()} onClose={onClose}>
      <Typography variant="body2" color="text.secondary">{t('Kept in this browser and used for every call.')}</Typography>
      <Pick label={t('Microphone')} value={choice.microphone} devices={devices.microphone} onChange={choose('microphone')}>
        <Box>{button('microphone', t('Test the microphone'), hear)}</Box>
        {trial?.kind === 'microphone' && <LinearProgress variant="determinate" value={trial.level} aria-label={t('How loud you are')} />}
      </Pick>
      <Pick label={t('Camera')} value={choice.camera} devices={devices.camera} onChange={choose('camera')}>
        <Box>{button('camera', t('Test the camera'), see)}</Box>
        {trial?.kind === 'camera' && (
          <Box component="video" autoPlay playsInline muted aria-label={t('What your camera sees')} ref={(el: HTMLVideoElement | null) => { if (el) el.srcObject = trial.stream; }} sx={{ width: 1, maxWidth: 360, borderRadius: 1 }} />
        )}
      </Pick>
      <Pick label={t('Speaker')} value={choice.speaker} devices={devices.speaker} onChange={choose('speaker')}>
        <Box>{button('speaker', t('Play a sound'), play)}</Box>
      </Pick>
    </FormDialog>
  );
}
