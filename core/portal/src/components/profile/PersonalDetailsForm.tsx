import { Alert, Button, Card, CardContent, Stack, TextField, Typography } from '@mui/material';
import { useState } from 'react';
import { DatePicker } from '@mui/x-date-pickers/DatePicker';
import { Controller, useForm } from 'react-hook-form';
import type { ProfileInput } from '../../../server/authSchemas.ts';
import { api, type PublicUser } from '../../api.ts';
import { dateToIso, isoToDate } from '../../dates.tsx';
import { profileForm } from '../../forms/auth.ts';
import { checkWith } from '../../forms/check.ts';
import { fieldErrors } from '../login/submitError.ts';

const MIN_DOB = new Date(1900, 0, 1);

export function PersonalDetailsForm({ user, onSaved }: Readonly<{ user: PublicUser; onSaved: (user: PublicUser) => void }>) {
  const [status, setStatus] = useState<{ ok: boolean; message: string } | null>(null);
  const { register, control, handleSubmit, setError, reset, formState: { errors, isSubmitting, isDirty } } = useForm<ProfileInput>({
    resolver: checkWith(profileForm),
    values: { name: user.name, dob: user.dob ?? '' },
  });

  const onSubmit = handleSubmit(async (values) => {
    setStatus(null);
    try {
      const saved = await api<PublicUser>('/profile', { method: 'PUT', body: values });
      onSaved(saved);
      reset({ name: saved.name, dob: saved.dob ?? '' });
      setStatus({ ok: true, message: 'Your details were saved.' });
    } catch (error) {
      if (!fieldErrors(error, ['name', 'dob'], setError)) setStatus({ ok: false, message: error instanceof Error ? error.message : 'Save failed' });
    }
  });

  return (
    <Card>
      <CardContent>
        <Typography variant="h6" component="h3">Personal details</Typography>
        <Typography variant="body2" color="text.secondary" sx={{ mb: 2 }}>Your name appears in the header and on projects you create.</Typography>
        <form onSubmit={(event) => void onSubmit(event)} noValidate>
          <Stack spacing={2.5}>
            <TextField label="Full name" autoComplete="name" {...register('name')} error={!!errors.name} helperText={errors.name?.message} />
            <Controller
              name="dob"
              control={control}
              render={({ field }) => (
                <DatePicker
                  inputRef={field.ref}
                  label="Date of birth (optional)"
                  value={isoToDate(field.value)}
                  onChange={(value) => field.onChange(dateToIso(value))}
                  disableFuture
                  minDate={MIN_DOB}
                  openTo="year"
                  views={['year', 'month', 'day']}
                  slotProps={{
                    field: { clearable: true, onClear: () => field.onChange('') },
                    textField: {
                      onBlur: field.onBlur,
                      error: !!errors.dob,
                      helperText: errors.dob?.message ?? 'Optional. Stored only in your profile and never shared. Clear the field to remove it.',
                    },
                  }}
                />
              )}
            />
            {status && <Alert severity={status.ok ? 'success' : 'error'}>{status.message}</Alert>}
            <Stack direction="row">
              <Button type="submit" variant="contained" disabled={isSubmitting || !isDirty}>{isSubmitting ? 'Saving…' : 'Save details'}</Button>
            </Stack>
          </Stack>
        </form>
      </CardContent>
    </Card>
  );
}
