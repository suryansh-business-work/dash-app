/** Records a voice note or a short video in the browser and uploads it, to be kept on an activity. */
import { errorMessage, notifyError, uploadFile, usePortal, type FileValue } from '@dashapp/platform-ui';
import MicNoneOutlined from '@mui/icons-material/MicNoneOutlined';
import StopCircleOutlined from '@mui/icons-material/StopCircleOutlined';
import VideocamOutlined from '@mui/icons-material/VideocamOutlined';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Dialog from '@mui/material/Dialog';
import DialogActions from '@mui/material/DialogActions';
import DialogContent from '@mui/material/DialogContent';
import DialogTitle from '@mui/material/DialogTitle';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useEffect, useRef, useState } from 'react';

type What = 'voice' | 'video';
/** Chosen so the longest recording stays under the 25 MB a file may have. */
const MOST_MINUTES: Record<What, number> = { voice: 30, video: 5 };
const RATE = { audioBitsPerSecond: 48_000, videoBitsPerSecond: 550_000 };

type Taken = { file: File; url: string };

export function RecordingDialog({ onClose, onReady }: Readonly<{ onClose: () => void; onReady: (what: What, file: FileValue) => void }>) {
  const { org } = usePortal();
  const [what, setWhat] = useState<What>('voice');
  const [recorder, setRecorder] = useState<MediaRecorder | null>(null);
  const [seconds, setSeconds] = useState(0);
  const [taken, setTaken] = useState<Taken | null>(null);
  const [sending, setSending] = useState(false);
  const picture = useRef<HTMLVideoElement>(null);

  useEffect(() => {
    if (!recorder) return undefined;
    if (picture.current) picture.current.srcObject = recorder.stream;
    const end = Date.now() + MOST_MINUTES[what] * 60_000;
    const tick = setInterval(() => {
      setSeconds((s) => s + 1);
      if (Date.now() >= end) recorder.stop();
    }, 1000);
    return () => {
      clearInterval(tick);
      // Closed in the middle: nothing is kept, and the microphone and camera go off.
      recorder.stream.getTracks().forEach((t) => t.stop());
    };
  }, [recorder, what]);
  useEffect(() => () => { if (taken) URL.revokeObjectURL(taken.url); }, [taken]);

  const start = async (kind: What) => {
    try {
      const stream = await navigator.mediaDevices.getUserMedia({ audio: true, video: kind === 'video' });
      const made = new MediaRecorder(stream, RATE);
      const parts: Blob[] = [];
      made.ondataavailable = (e) => { parts.push(e.data); };
      made.onstop = () => {
        const end = made.mimeType.includes('mp4') ? 'mp4' : 'webm';
        const file = new File(parts, `${kind}-recording.${end}`, { type: `video/${end}` });
        setTaken({ file, url: URL.createObjectURL(file) });
        setRecorder(null);
      };
      made.start();
      setWhat(kind);
      setSeconds(0);
      setTaken(null);
      setRecorder(made);
    } catch {
      notifyError('The browser did not give the microphone or camera. Allow it for this site and try again.');
    }
  };
  const send = async (file: File) => {
    setSending(true);
    try {
      onReady(what, await uploadFile(org.slug, file, { module: 'activities', field: 'files' }));
    } catch (e) {
      notifyError(errorMessage(e));
      setSending(false);
    }
  };

  return (
    <Dialog open onClose={onClose} fullWidth maxWidth="sm" aria-labelledby="recording-title">
      <DialogTitle id="recording-title">Record</DialogTitle>
      <DialogContent>
        <Stack spacing={2}>
          {!recorder && !taken && <Typography variant="body2" color="text.secondary">A voice recording can be {MOST_MINUTES.voice} minutes long, a video {MOST_MINUTES.video}. It is kept on an activity.</Typography>}
          {recorder && (
            <>
              {what === 'video' && <Box component="video" ref={picture} aria-label="Camera" autoPlay muted playsInline sx={{ width: '100%', borderRadius: 1 }} />}
              <Typography role="timer">Recording: {Math.floor(seconds / 60)} min {seconds % 60} s</Typography>
            </>
          )}
          {taken && <Box component={what === 'video' ? 'video' : 'audio'} src={taken.url} aria-label="Recording" controls sx={{ width: '100%' }} />}
          {recorder ? (
            <Button variant="contained" startIcon={<StopCircleOutlined />} onClick={() => recorder.stop()}>Stop</Button>
          ) : (
            <Stack direction="row" spacing={1}>
              <Button variant="outlined" startIcon={<MicNoneOutlined />} disabled={sending} onClick={() => void start('voice')}>Record voice</Button>
              <Button variant="outlined" startIcon={<VideocamOutlined />} disabled={sending} onClick={() => void start('video')}>Record video</Button>
            </Stack>
          )}
        </Stack>
      </DialogContent>
      <DialogActions>
        <Button color="inherit" onClick={onClose}>Cancel</Button>
        <Button variant="contained" disabled={!taken || sending} onClick={() => void send(taken!.file)}>{sending ? 'Saving…' : 'Use recording'}</Button>
      </DialogActions>
    </Dialog>
  );
}
