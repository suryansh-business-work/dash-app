/**
 * The video of a learning in its form: a link, or a video sent from a device. A sent video is read by the server, which
 * says how long it is and how it is shaped; the length then stops being typed. Taking the video off goes back to the link.
 */
import { ApiError, errorMessage, FormNumber, FormText, useFormField, useFormScope, usePortal } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import LinearProgress from '@mui/material/LinearProgress';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useRef, useState } from 'react';
import { sendVideo } from './api.ts';

/** What is known of the video a learning holds. */
export type Held = { name?: string; bytes?: number | null; width?: number | null; height?: number | null };

const megabytes = (bytes: number) => `${(bytes / (1024 * 1024)).toFixed(1)} MB`;

export function describe(seconds: number, held: Held): string {
  const parts = [`${seconds} seconds`];
  if (held.width && held.height) parts.push(`${held.height > held.width ? 'vertical' : 'wide'} ${held.width}×${held.height}`);
  if (held.bytes) parts.push(megabytes(held.bytes));
  return parts.join(' · ');
}

export function VideoSection({ held: start }: Readonly<{ held: Held | null }>) {
  const { org } = usePortal();
  const form = useFormScope();
  const file = useFormField<string>('videoFile');
  const length = useFormField<string>('durationSec');
  const [held, setHeld] = useState<Held>(start ?? {});
  const [progress, setProgress] = useState<number | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const input = useRef<HTMLInputElement>(null);

  const pick = async (picked: File | undefined) => {
    if (!picked) return;
    setProblem(null);
    setProgress(0);
    try {
      const sent = await sendVideo(org.slug, picked, setProgress);
      const next = { name: picked.name, bytes: sent.video.size, width: sent.width, height: sent.height };
      form.setValue('videoFile', sent.video.id, { shouldDirty: true });
      form.setValue('durationSec', String(sent.durationSec ?? ''), { shouldDirty: true });
      form.clearErrors(['videoFile', 'videoUrl', 'durationSec']);
      setHeld(next);
    } catch (failure) {
      setProblem((failure instanceof ApiError && failure.fields.video) || errorMessage(failure));
    } finally {
      setProgress(null);
      input.current!.value = '';
    }
  };
  const takeOff = () => {
    form.setValue('videoFile', '', { shouldDirty: true });
    setHeld({});
  };
  return (
    <Stack spacing={1.5}>
      {file.value ? (
        <Alert severity="success" action={<Button color="inherit" size="small" onClick={takeOff} sx={{ minHeight: 44 }}>Take it off</Button>}>
          {held.name ?? 'Video from your device'}: {describe(Number(length.value) || 0, held)}
        </Alert>
      ) : (
        <FormText name="videoUrl" label="Video link" size="small" hint="An https link to the video file, or send one from your device." />
      )}
      {file.error && <Typography color="error" variant="caption">{file.error}</Typography>}
      <Box>
        <input ref={input} type="file" accept="video/mp4,video/quicktime,video/webm,.mp4,.mov,.m4v,.webm" hidden aria-label="Video file" onChange={(e) => void pick(e.target.files?.[0])} />
        <Button variant="outlined" color="inherit" size="small" disabled={progress !== null} onClick={() => input.current!.click()} sx={{ minHeight: 44 }}>
          {file.value ? 'Send another video' : 'Send a video'}
        </Button>
      </Box>
      {progress !== null && <LinearProgress variant="determinate" value={Math.round(progress * 100)} aria-label="Sending the video" />}
      {problem && <Alert severity="error">{problem}</Alert>}
      <FormNumber name="durationSec" label="Length (seconds)" size="small" disabled={Boolean(file.value)} hint={file.value ? 'Read from the video.' : undefined} />
    </Stack>
  );
}
