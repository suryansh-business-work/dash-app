import { Alert, Button, Stack } from '@mui/material';
import { useState } from 'react';
import type { SignUpStep } from '../../../server/account/signUp.ts';
import { api, ApiError } from '../../api.ts';
import { confirmMessageForm } from '../../forms/account.ts';
import { useAccountForm } from '../account/useAccountForm.ts';
import { AuthField, FormError, SubmitButton, TAP } from './fields.tsx';

type Props = Readonly<{
  /** Where the form went, and what follows the code. */
  path?: string; submit?: string;
  step: SignUpStep['verify']; color?: string | undefined; onDone: () => Promise<void>;
  /** Back to the form; with an error when the server has something to say about what was filled in there. */
  onBack: (error?: ApiError) => void;
}>;

const aboutTheForm = (error: unknown): error is ApiError => error instanceof ApiError && (!!error.fields.email || !!error.fields.dob || !!error.fields.plan || !!error.fields.company);

/** The code from the email, which proves the address before the account is made. */
export function SignUpCodeForm({ path = '/auth/signup', submit = 'Create account', step, color, onDone, onBack }: Props) {
  const [sentAgain, setSentAgain] = useState(false);
  const [sending, setSending] = useState(false);
  const [sendProblem, setSendProblem] = useState<string | null>(null);
  const form = useAccountForm(confirmMessageForm, { challenge: step.challenge, code: '' }, async (values) => {
    setSendProblem(null);
    try {
      await api(`${path}/confirm`, { method: 'POST', body: values });
    } catch (error) {
      if (!aboutTheForm(error)) throw error;
      onBack(error);
      return;
    }
    await onDone();
  });

  const sendAgain = async () => {
    setSending(true);
    setSendProblem(null);
    setSentAgain(false);
    try {
      await api(`${path}/send`, { method: 'POST', body: { challenge: step.challenge } });
      setSentAgain(true);
    } catch (error) {
      if (aboutTheForm(error)) onBack(error);
      else setSendProblem(error instanceof ApiError ? error.message : 'Could not reach the server. Try again.');
    } finally {
      setSending(false);
    }
  };
  const { ref, ...code } = form.form.register('code');

  return (
    <form onSubmit={form.onSubmit} noValidate>
      <Stack spacing={3}>
        <FormError>{sendProblem ?? form.problem}</FormError>
        <Alert severity="info" role="status">{sentAgain ? `We sent another code to ${step.sentTo}. Only the newest one works.` : `We sent a code to ${step.sentTo}.`}</Alert>
        <AuthField
          label="Code from the email" hint="6 digits. It works for 10 minutes" error={form.errorOf('code')} autoFocus autoComplete="one-time-code" {...code} inputRef={ref}
          inputProps={{ inputMode: 'numeric', autoCapitalize: 'none', spellCheck: false }}
        />
        <SubmitButton busy={form.busy} busyLabel="Checking…" color={color}>{submit}</SubmitButton>
        <Stack spacing={0.5} sx={{ alignItems: 'center' }}>
          <Button onClick={() => { if (!sending) void sendAgain(); }} aria-disabled={sending} sx={{ minHeight: TAP, color: 'text.primary', textDecoration: 'underline' }}>Send another code</Button>
          <Button onClick={() => onBack()} sx={{ minHeight: TAP, color: 'text.primary', textDecoration: 'underline' }}>Back to the form</Button>
        </Stack>
      </Stack>
    </form>
  );
}
