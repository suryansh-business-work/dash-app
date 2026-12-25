/** Showing with an SMS code that a phone number is yours. The code is typed on a page of its own, so it never passes through here. */
import { ApiError, Card, errorMessage, msg, StatusChip, t } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useCallback, useState } from 'react';
import { call, type PhoneProof } from './api.ts';
import { useAnswer } from './common.tsx';

const digits = (number: string) => number.replace(/\D/g, '').replace(/^00/, '');
const ASK = msg('Confirm by SMS');

export function PhoneCode({ path, keyed, start, number }: Readonly<{ path: string; keyed?: string; start: PhoneProof | null; number: string }>) {
  const [proof, setProof] = useState(start);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState('');
  const own = proof && digits(proof.phone) === digits(number) ? proof : null;
  const waits = own?.status === 'asked' || own?.status === 'sent';
  const look = useCallback(() => {
    // One that fails is asked again a moment later.
    call<PhoneProof>(path, { key: keyed }).then(setProof, () => setProof((p) => ({ ...p! })));
  }, [path, keyed]);
  useAnswer(waits, proof, look);
  const ask = async () => {
    setBusy(true);
    setProblem('');
    await call<PhoneProof>(path, { method: 'POST', key: keyed, body: { phone: number } }).then(setProof, (e: unknown) => {
      setProblem((e instanceof ApiError && e.fields.phone) || errorMessage(e));
    });
    setBusy(false);
  };
  if (!number.trim()) return null;
  if (own?.status === 'verified') return <StatusChip label={t('Confirmed by SMS')} tone="good" />;
  const wrong = problem || own?.problem;
  return (
    <Stack spacing={1} sx={{ alignItems: 'flex-start' }}>
      {wrong && <Alert severity="warning">{wrong}</Alert>}
      {own?.status === 'asked' && <Typography role="status" variant="body2">{t('The code is on its way…')}</Typography>}
      {own?.status === 'sent' && (
        <Alert severity="info" action={own.page && <Button color="inherit" href={own.page} target="_blank" rel="noopener noreferrer">{t('Type the code')}</Button>}>
          {t('We sent a code to {{phone}}. Type it on the page that opens, then come back here.', { phone: own.phone })}
        </Alert>
      )}
      {!waits && <Button variant="outlined" color="inherit" disabled={busy} onClick={() => void ask()}>{t(ASK)}</Button>}
    </Stack>
  );
}

/** The phone number of the signed-in person, on the partner's side. */
export function PhoneCard({ path, start }: Readonly<{ path: string; start: PhoneProof | null }>) {
  const [number, setNumber] = useState(start?.phone ?? '');
  return (
    <Card title={t('Your phone')}>
      <Stack spacing={1.5} sx={{ alignItems: 'flex-start' }}>
        <Typography variant="body2" color="text.secondary">{t('We put a number you confirmed on your requests, so the team can call you. Only you and the team see it.')}</Typography>
        <TextField label={t('Phone')} type="tel" autoComplete="tel" value={number} onChange={(e) => setNumber(e.target.value)} helperText={t('With the country code, like +91 98765 43210')} slotProps={{ htmlInput: { maxLength: 30 } }} sx={{ maxWidth: 360, width: '100%' }} />
        <PhoneCode path={`${path}/phone`} start={start} number={number} />
      </Stack>
    </Card>
  );
}
