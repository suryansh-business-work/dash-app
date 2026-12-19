import { Alert, Box, Button, Stack } from '@mui/material';
import { useState } from 'react';
import type { Method } from '../../../server/account/schemas.ts';
import type { SecondStep } from '../../../server/account/signIn.ts';
import { api, ApiError } from '../../api.ts';
import { secondStepForm } from '../../forms/account.ts';
import { useAccountForm } from '../account/useAccountForm.ts';
import { AuthField, FormError, SubmitButton, TAP } from './fields.tsx';

const WORDS: Record<Method, { label: string; hint: string; other: string }> = {
  app: { label: 'Code from your authenticator app', hint: 'The 6 digits it shows now', other: 'Use my authenticator app' },
  message: { label: 'Code we sent you', hint: '6 digits. It works for 10 minutes', other: 'Send me a code' },
  recovery: { label: 'Recovery code', hint: 'One of the codes you saved. Each works once', other: 'Use a recovery code' },
};

type Props = Readonly<{ step: SecondStep['twoFactor']; color?: string | undefined; onDone: () => Promise<void>; onBack: () => void }>;

/** The second question after the password, in the same frame. */
export function SecondStepForm({ step, color, onDone, onBack }: Props) {
  const [method, setMethod] = useState<Method>(step.methods[0] ?? 'recovery');
  const [sentTo, setSentTo] = useState<string | null>(null);
  const [sending, setSending] = useState(false);
  const form = useAccountForm(secondStepForm, { challenge: step.challenge, method, code: '' }, async (values) => {
    await api('/auth/two-factor', { method: 'POST', body: { ...values, method } });
    await onDone();
  });
  const [sendProblem, setSendProblem] = useState<string | null>(null);

  const send = async () => {
    setSending(true);
    setSendProblem(null);
    try {
      setSentTo((await api<{ sentTo: string }>('/auth/two-factor/send', { method: 'POST', body: { challenge: step.challenge } })).sentTo);
    } catch (error) {
      setSendProblem(error instanceof ApiError ? error.message : 'Could not reach the server. Try again.');
    } finally {
      setSending(false);
    }
  };
  const choose = (next: Method) => {
    setMethod(next);
    form.form.reset({ challenge: step.challenge, method: next, code: '' });
    if (next === 'message' && !sentTo) void send();
  };
  const { ref, ...code } = form.form.register('code');

  return (
    <form onSubmit={form.onSubmit} noValidate>
      <Stack spacing={3}>
        <FormError>{form.problem ?? sendProblem}</FormError>
        {method === 'message' && (
          <Box>
            {sentTo && <Alert severity="info" role="status" sx={{ mb: 1.5 }}>We sent a code to {sentTo}.</Alert>}
            <Button variant="outlined" fullWidth onClick={() => void send()} disabled={sending} sx={{ minHeight: TAP }}>{sentTo ? 'Send another code' : `Send a code to ${step.channel?.to ?? 'me'}`}</Button>
          </Box>
        )}
        <AuthField
          key={method} label={WORDS[method].label} hint={WORDS[method].hint} error={form.errorOf('code')} autoFocus autoComplete="one-time-code" {...code} inputRef={ref}
          inputProps={{ inputMode: method === 'recovery' ? 'text' : 'numeric', autoCapitalize: 'none', spellCheck: false }}
        />
        <SubmitButton busy={form.busy} busyLabel="Checking…" color={color}>Sign in</SubmitButton>
        <Stack spacing={0.5} sx={{ alignItems: 'center' }}>
          {step.methods.filter((other) => other !== method).map((other) => (
            <Button key={other} onClick={() => choose(other)} sx={{ minHeight: TAP, color: 'text.primary', textDecoration: 'underline' }}>{WORDS[other].other}</Button>
          ))}
          <Button onClick={onBack} sx={{ minHeight: TAP, color: 'text.primary', textDecoration: 'underline' }}>Back to the password</Button>
        </Stack>
      </Stack>
    </form>
  );
}
