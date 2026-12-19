import { Alert, Button, Card, CardContent, Stack, TextField, Typography } from '@mui/material';
import { useState } from 'react';
import { useForm } from 'react-hook-form';
import type { EmailChangeInput } from '../../../server/authSchemas.ts';
import { api, type PublicUser } from '../../api.ts';
import { emailChangeForm } from '../../forms/auth.ts';
import { checkWith } from '../../forms/check.ts';
import { fieldErrors } from '../login/submitError.ts';

/** Changes the sign-in email; requires the current password (reauthentication, per standards/AUTH.md). */
export function EmailForm({ user, onSaved }: Readonly<{ user: PublicUser; onSaved: (user: PublicUser) => void }>) {
  const [status, setStatus] = useState<{ ok: boolean; message: string } | null>(null);
  const { register, handleSubmit, setError, reset, formState: { errors, isSubmitting } } = useForm<EmailChangeInput>({
    resolver: checkWith(emailChangeForm),
    defaultValues: { email: '', currentPassword: '' },
  });

  const onSubmit = handleSubmit(async (values) => {
    setStatus(null);
    try {
      const saved = await api<PublicUser>('/profile/email', { method: 'PUT', body: values });
      onSaved(saved);
      reset({ email: '', currentPassword: '' });
      setStatus({ ok: true, message: `Your email is now ${saved.email}. Use it the next time you sign in.` });
    } catch (error) {
      if (!fieldErrors(error, ['email', 'currentPassword'], setError)) setStatus({ ok: false, message: error instanceof Error ? error.message : 'Email change failed' });
    }
  });

  return (
    <Card>
      <CardContent>
        <Typography variant="h6" component="h3">Email address</Typography>
        <Typography variant="body2" color="text.secondary" sx={{ mb: 2 }}>
          Current email: <strong>{user.email}</strong>. Enter your password to confirm the change.
        </Typography>
        <form onSubmit={(event) => void onSubmit(event)} noValidate>
          <Stack spacing={2.5}>
            <TextField label="New email" type="email" autoComplete="email" {...register('email')} error={!!errors.email} helperText={errors.email?.message} />
            <TextField
              label="Current password" type="password" autoComplete="current-password" {...register('currentPassword')}
              error={!!errors.currentPassword} helperText={errors.currentPassword?.message}
            />
            {status && <Alert severity={status.ok ? 'success' : 'error'}>{status.message}</Alert>}
            <Stack direction="row">
              <Button type="submit" variant="contained" disabled={isSubmitting}>{isSubmitting ? 'Changing…' : 'Change email'}</Button>
            </Stack>
          </Stack>
        </form>
      </CardContent>
    </Card>
  );
}
