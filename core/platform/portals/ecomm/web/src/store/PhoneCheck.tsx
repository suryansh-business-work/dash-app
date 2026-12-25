/** Proves the phone number of an order that is paid at the door: a code goes to it and is typed in on a page of its own, which this browser never hears the code from. */
import { ApiError, errorMessage, StatusChip, t } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { post, useStore, type PhoneState } from './api.ts';
import { useAgain } from './forms.tsx';

/** `at`: the key of the order that is being placed. The number may have changed since a code was sent: `key` this with it. */
export function PhoneCheck({ at, phone, error, onWrong }: Readonly<{ at: string; phone: string; error?: string; onWrong: (message: string) => void }>) {
  const { api } = useStore();
  const [check, setCheck] = useState<PhoneState | null>(null);
  const [problem, setProblem] = useState('');
  const [busy, setBusy] = useState(false);
  const status = check?.status ?? '';
  useAgain(status === 'asked' || status === 'sent', () => post<PhoneState>(`${api}/phone/state`, { key: at, id: check!.id }).then(setCheck, () => undefined));

  const send = async () => {
    setBusy(true);
    setProblem('');
    onWrong('');
    try {
      setCheck(await post<PhoneState>(`${api}/phone`, { key: at, phone }));
    } catch (failed) {
      // A wrong number is told at its field.
      const wrong = failed instanceof ApiError ? failed.fields.phone : undefined;
      if (wrong) onWrong(wrong);
      setProblem(wrong ?? errorMessage(failed));
    }
    setBusy(false);
  };
  const verified = status === 'verified';
  const over = status === 'failed' || status === 'expired';
  return (
    <Stack spacing={1} role="group" aria-label={t('Confirm your phone number')} sx={{ mt: 1.5, alignItems: 'flex-start' }}>
      <Stack direction="row" role="status" sx={{ gap: 1, alignItems: 'center', flexWrap: 'wrap' }}>
        {verified && <StatusChip label={t('Number confirmed')} tone="good" />}
        {status === '' && <Typography variant="body2">{t('To pay at the door, confirm your phone number first. The shop sends a code to it.')}</Typography>}
        {status === 'asked' && <Typography variant="body2">{t('The code is on its way to {{phone}}.', { phone })}</Typography>}
        {status === 'sent' && <Typography variant="body2">{t('The code was sent to {{phone}}. Type it in on the page below, then come back here.', { phone })}</Typography>}
        {over && <Typography variant="body2">{status === 'failed' ? t('The code could not be sent, or was typed in wrong too often.') : t('The code is too old now.')} {t('Ask for a new one.')}</Typography>}
      </Stack>
      <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap' }}>
        {check?.page && !verified && !over && <Button component="a" href={check.page} target="_blank" rel="noopener noreferrer" variant="contained" color="inherit">{t('Type in the code')}</Button>}
        {!verified && <Button variant="outlined" color="inherit" disabled={busy || !phone.trim()} onClick={() => void send()}>{check ? t('Send a new code') : t('Send me the code')}</Button>}
      </Stack>
      {(problem || (error && !verified)) && <Alert severity="error">{problem || error}</Alert>}
    </Stack>
  );
}
