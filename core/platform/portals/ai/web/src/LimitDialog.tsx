/** A limit stopped an AI call: what is used up, when it starts again, and asking for more right here. */
import { ApiError, KeyValues, notifySuccess, usePortal } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Dialog from '@mui/material/Dialog';
import DialogActions from '@mui/material/DialogActions';
import DialogContent from '@mui/material/DialogContent';
import DialogTitle from '@mui/material/DialogTitle';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useId, useState } from 'react';
import { CHANNELS, count, Loaded, usd, when } from './common.tsx';
import { myLimitPath, type MyLimit, type Refusal } from './api.ts';
import { RequestDialog } from './Limits.tsx';

/** The limit in an error of the API, or null when something else went wrong. */
export function limitOf(err: unknown): Refusal | null {
  const body = err instanceof ApiError ? err.body as { limit?: Refusal } | null : null;
  return body?.limit ?? null;
}

const WHOSE: Record<Refusal['scope'], (key: string) => string> = {
  person: () => 'Your own allowance',
  channel: (key) => `All calls from: ${CHANNELS[key] ?? key}`,
  app: (key) => `The ${key} portal`,
  organization: () => 'The budget of your organization',
};
const PERIOD = { day: 'day', week: 'week', month: 'month' } as const;

export function LimitDialog({ refusal: r, onClose }: Readonly<{ refusal: Refusal; onClose: () => void }>) {
  const { org } = usePortal();
  const id = useId();
  const [asking, setAsking] = useState(false);
  const tokens = r.reason === 'tokens';
  const used = tokens ? `${count(r.usedTokens)} of ${count(r.limitTokens)} tokens` : `${usd(r.usedUsd)} of ${usd(r.limitUsd)}`;
  const rows: Array<[string, string]> = [['Limit', WHOSE[r.scope](r.key)]];
  if (r.reason !== 'blocked') rows.push([`Used this ${PERIOD[r.period]}`, used], ['Starts again', when(r.resetsAt)]);
  if (asking) {
    return <RequestDialog onClose={() => setAsking(false)} onDone={() => { notifySuccess('Sent. You get an email when an admin answers.'); onClose(); }} />;
  }
  return (
    <Dialog open onClose={onClose} aria-labelledby={id} fullWidth maxWidth="xs">
      <DialogTitle id={id}>{r.reason === 'blocked' ? 'AI is switched off here' : 'The AI limit is reached'}</DialogTitle>
      <DialogContent>
        <Stack spacing={2}>
          <Typography variant="body2">{r.message}</Typography>
          <KeyValues items={rows} />
          {r.scope === 'person' && (
            <Loaded<MyLimit> path={myLimitPath(org.slug)}>
              {(mine) => (mine.requests.some((q) => q.values.status === 'pending')
                ? <Typography variant="body2">You already asked for more. An admin has not answered yet.</Typography>
                : <Button variant="contained" sx={{ alignSelf: 'flex-start' }} onClick={() => setAsking(true)}>Ask for more</Button>)}
            </Loaded>
          )}
        </Stack>
      </DialogContent>
      <DialogActions><Button color="inherit" onClick={onClose}>Close</Button></DialogActions>
    </Dialog>
  );
}
