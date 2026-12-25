/** AI for the email of a campaign: say what it should do, and it writes the subject, the preview text and the message. */
import { errorMessage, orgApi, request, usePortal } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import { useState } from 'react';

export type WrittenEmail = { subject: string; preheader: string; body: string };

export function WriteEmail({ campaign, goal, now, onWritten }: Readonly<{ campaign: string; goal: string; now: string; onWritten: (w: WrittenEmail) => void }>) {
  const { org } = usePortal();
  const [open, setOpen] = useState(false);
  const [about, setAbout] = useState(goal);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState('');
  const write = async () => {
    setBusy(true);
    setProblem('');
    try {
      onWritten(await request<WrittenEmail>(`${orgApi(org.slug)}/campaigns/draft`, { method: 'POST', body: { campaign, about, now } }));
      setOpen(false);
    } catch (e) {
      setProblem(errorMessage(e));
    } finally {
      setBusy(false);
    }
  };
  if (!open) return <div><Button size="small" onClick={() => setOpen(true)}>Write with AI</Button></div>;
  return (
    <Stack spacing={1}>
      <TextField label="What the email should do" value={about} onChange={(e) => setAbout(e.target.value)} helperText="It replaces the subject, the preview text and the message, as plain text. Read it before you save." size="small" fullWidth multiline />
      {problem && <Alert severity="error">{problem}</Alert>}
      <Stack direction="row" spacing={1}>
        <Button size="small" variant="contained" disabled={busy || !about.trim()} onClick={() => void write()}>{busy ? 'Writing…' : 'Write it'}</Button>
        <Button size="small" onClick={() => setOpen(false)} aria-label="Close AI">Close</Button>
      </Stack>
    </Stack>
  );
}
