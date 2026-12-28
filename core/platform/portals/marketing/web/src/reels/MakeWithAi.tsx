/**
 * Who makes the reel: the AI provider whose key is in Integrations, or the person's own AI app (Claude and others) with
 * the subscription they have, which works in this portal over MCP and needs no key here.
 */
import { notifyError, notifySuccess, usePortal } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Dialog from '@mui/material/Dialog';
import DialogActions from '@mui/material/DialogActions';
import DialogContent from '@mui/material/DialogContent';
import DialogTitle from '@mui/material/DialogTitle';
import FormControl from '@mui/material/FormControl';
import FormControlLabel from '@mui/material/FormControlLabel';
import FormLabel from '@mui/material/FormLabel';
import Radio from '@mui/material/Radio';
import RadioGroup from '@mui/material/RadioGroup';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useId, useState } from 'react';
import { AiReelDialog } from './ReelDialogs.tsx';

type Way = 'key' | 'app';

/** What to ask the AI app for: it names the tools, so the app does not go for the one that needs a key. */
export const requestFor = (org: string) =>
  `Make a reel in the DashApp organization "${org}" about: (your topic). Write the plan yourself and use create_reel_from_plan, `
  + 'not create_reel_with_ai. Take the pictures and videos from list_reel_library. Then run check_reel, export_reel, and tell me when the video is ready.';

function CopyLine({ label, value, multiline = false }: Readonly<{ label: string; value: string; multiline?: boolean }>) {
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(value);
      notifySuccess('Copied.');
    } catch {
      notifyError('It could not be copied. Select it and copy it yourself.');
    }
  };
  return (
    <Stack direction="row" spacing={1} sx={{ alignItems: 'flex-start' }}>
      <TextField size="small" label={label} value={value} multiline={multiline} fullWidth slotProps={{ input: { readOnly: true } }} />
      <Button variant="outlined" color="inherit" aria-label={`Copy: ${label}`} onClick={() => void copy()}>Copy</Button>
    </Stack>
  );
}

export function MakeWithAi({ onClose, onDone }: Readonly<{ onClose: () => void; onDone: (id: string) => void }>) {
  const { org } = usePortal();
  const title = useId();
  const [way, setWay] = useState<Way>('app');
  const [asked, setAsked] = useState(false);
  if (asked) return <AiReelDialog onClose={onClose} onDone={onDone} />;
  return (
    <Dialog open onClose={onClose} fullWidth maxWidth="sm" aria-labelledby={title}>
      <DialogTitle id={title}>Who makes the reel?</DialogTitle>
      <DialogContent>
        <Stack spacing={2}>
          <FormControl>
            <FormLabel id={`${title}-way`}>Make it with</FormLabel>
            <RadioGroup aria-labelledby={`${title}-way`} value={way} onChange={(_, v) => setWay(v as Way)}>
              <FormControlLabel value="app" control={<Radio />} label="My own AI app, with my subscription (MCP)" />
              <FormControlLabel value="key" control={<Radio />} label="The AI key in Integrations" />
            </RadioGroup>
          </FormControl>
          {way === 'key' && <Typography variant="body2" color="text.secondary">The AI provider connected in Integrations plans the reel here. The provider bills each use.</Typography>}
          {way === 'app' && (
            <>
              <Typography variant="body2" color="text.secondary">
                Add this address as a custom connector in Claude, or in another AI app that takes MCP servers, and sign in with your DashApp account. No AI key is needed: your app plans the reel, and it shows up here.
              </Typography>
              <CopyLine label="Connector address" value={`${window.location.origin}/mcp`} />
              <CopyLine label="Then ask your app" value={requestFor(org.slug)} multiline />
              <Typography variant="body2" color="text.secondary">Pictures made from words and a voice read aloud still use a key in Integrations. Without one, use pictures and recordings from your library.</Typography>
            </>
          )}
        </Stack>
      </DialogContent>
      <DialogActions>
        <Button onClick={onClose}>{way === 'app' ? 'Done' : 'Cancel'}</Button>
        {way === 'key' && <Button variant="contained" onClick={() => setAsked(true)}>Continue</Button>}
      </DialogActions>
    </Dialog>
  );
}
