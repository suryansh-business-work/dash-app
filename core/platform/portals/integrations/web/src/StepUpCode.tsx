import { ApiError, FormText, errorMessage } from '@dashapp/platform-ui';
import { Alert, Button, Stack } from '@mui/material';
import { useState } from 'react';
import { askCode } from './api.ts';

/** The server answers `stepUp: true` when the organization wants an emailed code before keys change or leave. */
export const isStepUp = (err: unknown) => err instanceof ApiError && typeof err.body === 'object' && err.body !== null && (err.body as { stepUp?: unknown }).stepUp === true;

/** Asks for the code to be emailed, and takes it. Lives inside a form that has a `code` field. */
export function CodeField({ org }: Readonly<{ org: string }>) {
  const [said, setSaid] = useState<{ ok: boolean; text: string } | null>(null);
  const [busy, setBusy] = useState(false);
  async function ask() {
    setBusy(true);
    try {
      const sent = await askCode(org);
      setSaid({ ok: true, text: `A code was sent to ${sent.sentTo}. It works for ${sent.minutes} minutes, once.` });
    } catch (err) {
      setSaid({ ok: false, text: errorMessage(err) });
    } finally {
      setBusy(false);
    }
  }
  return (
    <Stack spacing={1.5}>
      <Alert severity="info">Your organization asks for a code before keys change or leave. It goes to your own email address.</Alert>
      <Button variant="outlined" onClick={() => void ask()} disabled={busy} sx={{ alignSelf: 'flex-start' }}>
        Email me a code
      </Button>
      {said && <Alert severity={said.ok ? 'success' : 'error'}>{said.text}</Alert>}
      <FormText name="code" label="Code from your email" autoComplete="one-time-code" slotProps={{ htmlInput: { inputMode: 'numeric', maxLength: 10 } }} />
    </Stack>
  );
}
