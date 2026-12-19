import { Alert, Button, Card, CardContent, Stack, TextField, Typography } from '@mui/material';
import { useState } from 'react';
import { useForm } from 'react-hook-form';
import type { PasswordChangeInput } from '../../../server/authSchemas.ts';
import { api } from '../../api.ts';
import { passwordChangeForm } from '../../forms/auth.ts';
import { checkWith } from '../../forms/check.ts';
import { fieldErrors } from '../login/submitError.ts';

/** Changes the password (a temporary one from an access email, too); other sessions are signed out. */
export function PasswordForm({ onChanged }: Readonly<{ onChanged?: () => void }>) {
  const [status, setStatus] = useState<{ ok: boolean; message: string } | null>(null);
  const { register, handleSubmit, setError, reset, formState: { errors, isSubmitting } } = useForm<PasswordChangeInput>({
    resolver: checkWith(passwordChangeForm),
    defaultValues: { currentPassword: '', newPassword: '' },
  });

  const onSubmit = handleSubmit(async (values) => {
    setStatus(null);
    try {
      const r = await api<{ changed: true; signedOut: number }>('/profile/password', { method: 'PUT', body: values });
      reset({ currentPassword: '', newPassword: '' });
      setStatus({ ok: true, message: r.signedOut > 0 ? `Password changed. ${r.signedOut} other session${r.signedOut === 1 ? ' was' : 's were'} signed out.` : 'Password changed.' });
      onChanged?.();
    } catch (error) {
      if (!fieldErrors(error, ['currentPassword', 'newPassword'], setError)) setStatus({ ok: false, message: error instanceof Error ? error.message : 'Password change failed' });
    }
  });

  return (
    <Card>
      <CardContent>
        <Typography variant="h6" component="h3">Password</Typography>
        <Typography variant="body2" color="text.secondary" sx={{ mb: 2 }}>
          Signed in with a temporary password from an email? Choose your own here. The app and the website use the same one.
        </Typography>
        <form onSubmit={(event) => void onSubmit(event)} noValidate>
          <Stack spacing={2.5}>
            <TextField
              label="Current password" type="password" autoComplete="current-password" {...register('currentPassword')}
              error={!!errors.currentPassword} helperText={errors.currentPassword?.message}
            />
            <TextField
              label="New password" type="password" autoComplete="new-password" {...register('newPassword')}
              error={!!errors.newPassword} helperText={errors.newPassword?.message ?? 'At least 8 characters.'}
            />
            {status && <Alert severity={status.ok ? 'success' : 'error'}>{status.message}</Alert>}
            <Stack direction="row">
              <Button type="submit" variant="contained" disabled={isSubmitting}>{isSubmitting ? 'Changing…' : 'Change password'}</Button>
            </Stack>
          </Stack>
        </form>
      </CardContent>
    </Card>
  );
}
