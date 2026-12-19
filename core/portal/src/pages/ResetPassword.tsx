import { Alert, Stack } from '@mui/material';
import { useState } from 'react';
import { useForm } from 'react-hook-form';
import { useLocation, useNavigate } from 'react-router-dom';
import { api, ApiError } from '../api.ts';
import { useAuth } from '../auth.tsx';
import { AuthShell } from '../components/AuthShell.tsx';
import { AuthLink, FormError, FormNote, PasswordField, SubmitButton } from '../components/login/fields.tsx';
import { submitError } from '../components/login/submitError.ts';
import { passwordResetForm } from '../forms/auth.ts';
import { checkWith } from '../forms/check.ts';
import type { AuthPageProps } from './SignIn.tsx';

/** The page the emailed link opens. The token is after the #, so it never reaches a log on the way. */
export function ResetPasswordPage({ base, page, notice }: AuthPageProps) {
  const { refresh } = useAuth();
  const navigate = useNavigate();
  const token = new URLSearchParams(useLocation().hash.slice(1)).get('token') ?? '';
  const [formError, setFormError] = useState<string | null>(null);
  const [gone, setGone] = useState(token === '');
  const { register, handleSubmit, setError, formState: { errors, isSubmitting } } = useForm<{ password: string }>({
    resolver: checkWith(passwordResetForm), defaultValues: { password: '' },
  });

  const onSubmit = handleSubmit(async ({ password }) => {
    setFormError(null);
    try {
      await api('/auth/reset', { method: 'POST', body: { token, password } });
      // Every session has ended, also the one of this browser. The address without the used token replaces this one.
      await refresh();
      await navigate(base ?? '/signin', { replace: true, state: { passwordChanged: true } });
    } catch (error) {
      if (error instanceof ApiError && error.status === 400 && Object.keys(error.fields).length === 0) setGone(true);
      else submitError(error, ['password'], setError, setFormError);
    }
  });

  if (gone) {
    return (
      <AuthShell page={page} title="This link does not work any more">
        <Stack spacing={3}>
          <Alert severity="warning" role="alert">It has expired, was already used, or is not complete. Ask for a new one; it arrives in a moment.</Alert>
          <FormNote><AuthLink to={base ? `${base}/forgot` : '/forgot-password'}>Send me a new link</AuthLink></FormNote>
          <FormNote><AuthLink to={base ?? '/signin'}>Back to sign in</AuthLink></FormNote>
        </Stack>
      </AuthShell>
    );
  }

  return (
    <AuthShell page={page} notice={notice} title="Choose a new password" subtitle="You will be signed out on every device, and sign in again with the new password.">
      <form onSubmit={(event) => { if (isSubmitting) event.preventDefault(); else void onSubmit(event); }} noValidate>
        <Stack spacing={3}>
          <FormError>{formError}</FormError>
          <PasswordField label="New password" autoComplete="new-password" autoFocus {...register('password')} error={errors.password?.message} hint="At least 8 characters." />
          <SubmitButton busy={isSubmitting} busyLabel="Saving…" color={page?.brandColor}>Save the new password</SubmitButton>
        </Stack>
      </form>
    </AuthShell>
  );
}
