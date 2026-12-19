import { Alert, Stack, Typography } from '@mui/material';
import { useState } from 'react';
import { useForm } from 'react-hook-form';
import { RESET_MINUTES } from '../../server/account/constants.ts';
import type { ResetRequestInput } from '../../server/authSchemas.ts';
import { api } from '../api.ts';
import { AuthShell } from '../components/AuthShell.tsx';
import { AuthField, AuthLink, FormError, FormNote, SubmitButton } from '../components/login/fields.tsx';
import { submitError } from '../components/login/submitError.ts';
import { resetRequestForm } from '../forms/auth.ts';
import { checkWith } from '../forms/check.ts';
import type { AuthPageProps } from './SignIn.tsx';

/** Asks for the email with the link. What it says never tells whether the address has an account. */
export function ForgotPasswordPage({ base, page, notice }: AuthPageProps) {
  const [formError, setFormError] = useState<string | null>(null);
  const [sentTo, setSentTo] = useState<string | null>(null);
  const { register, handleSubmit, setError, formState: { errors, isSubmitting } } = useForm<ResetRequestInput>({
    resolver: checkWith(resetRequestForm), defaultValues: { email: '' },
  });

  const onSubmit = handleSubmit(async ({ email }) => {
    setFormError(null);
    try {
      await api('/auth/forgot', { method: 'POST', body: { email, page: base?.replace('/login/', '') } });
      setSentTo(email);
    } catch (error) {
      submitError(error, ['email'], setError, setFormError);
    }
  });

  const back = <FormNote><AuthLink to={base ?? '/signin'}>Back to sign in</AuthLink></FormNote>;

  if (sentTo) {
    return (
      <AuthShell page={page} title="Check your email">
        <Stack spacing={3}>
          <Alert severity="success" role="status">
            If there is an account for <strong>{sentTo}</strong>, we sent it a link to choose a new password. It works once, for {RESET_MINUTES} minutes.
          </Alert>
          <Typography sx={{ color: 'text.secondary' }}>Nothing there after a few minutes? Look in the spam folder, or check the address for typing mistakes.</Typography>
          <SubmitButton type="button" color={page?.brandColor} onClick={() => setSentTo(null)}>Use another address</SubmitButton>
          {back}
        </Stack>
      </AuthShell>
    );
  }

  return (
    <AuthShell page={page} notice={notice} title="Forgot your password?" subtitle="Enter the email you sign in with. We send you a link to choose a new password.">
      <form onSubmit={(event) => { if (isSubmitting) event.preventDefault(); else void onSubmit(event); }} noValidate>
        <Stack spacing={3}>
          <FormError>{formError}</FormError>
          <AuthField label="Email" type="email" autoComplete="username" autoFocus inputProps={{ inputMode: 'email', autoCapitalize: 'none', spellCheck: false }} {...register('email')} error={errors.email?.message} />
          <SubmitButton busy={isSubmitting} busyLabel="Sending…" color={page?.brandColor}>Send the link</SubmitButton>
          {back}
        </Stack>
      </form>
    </AuthShell>
  );
}
