import { Alert, Button, Card, CardContent, Stack, Typography } from '@mui/material';
import { useMemo, useState } from 'react';
import { DATE_FORMATS, TIME_FORMATS, type Formats } from '../../../server/account/formatRules.ts';
import { api, type PublicUser } from '../../api.ts';
import { sampleOf } from '../../dates.tsx';
import { formatsForm } from '../../forms/formats.ts';
import { ChoiceField } from '../account/ChoiceField.tsx';
import { useAccountForm } from '../account/useAccountForm.ts';
import { FormError } from '../login/fields.tsx';

/** A person's own time zone, date and time format. */
export function FormatsForm({ user, onSaved }: Readonly<{ user: PublicUser; onSaved: (user: PublicUser) => void }>) {
  const [saved, setSaved] = useState(false);
  const { form, field, problem, busy, onSubmit } = useAccountForm<Formats>(formatsForm, user.formats, async (values) => {
    setSaved(false);
    const next = await api<PublicUser>('/profile/formats', { method: 'PUT', body: values });
    form.reset(next.formats);
    onSaved(next);
    setSaved(true);
  });
  const here = Intl.DateTimeFormat().resolvedOptions().timeZone;
  // A zone that was saved by another browser may be one this one does not list.
  const zones = useMemo(() => [...new Set([user.formats.timeZone, 'UTC', ...Intl.supportedValuesOf('timeZone')])].filter(Boolean).map((value) => ({ value, label: value.replaceAll('_', ' ') })), [user.formats.timeZone]);
  const samples = (patterns: readonly string[]) => patterns.map((value) => ({ value, label: value ? sampleOf(value) : 'Not chosen' }));
  return (
    <Card>
      <CardContent>
        <Typography variant="h6" component="h3">Dates and times</Typography>
        <Typography variant="body2" color="text.secondary" sx={{ mb: 2 }}>Your date and time format is used in every portal, before the one of your organization.</Typography>
        <form onSubmit={onSubmit} noValidate>
          <Stack spacing={2.5}>
            <ChoiceField label="Time zone" choices={[{ value: '', label: `Of this device (${here.replaceAll('_', ' ')})` }, ...zones]} {...field('timeZone', 'For your account pages and the emails about your account')} />
            <ChoiceField label="Date format" choices={samples(DATE_FORMATS)} {...field('dateFormat')} />
            <ChoiceField label="Time format" choices={samples(TIME_FORMATS)} {...field('timeFormat')} />
            <FormError>{problem}</FormError>
            {saved && !form.formState.isDirty && <Alert severity="success" role="status">Your formats were saved. Open portals use them after a reload.</Alert>}
            <Stack direction="row"><Button type="submit" variant="contained" disabled={busy || !form.formState.isDirty}>{busy ? 'Saving…' : 'Save formats'}</Button></Stack>
          </Stack>
        </form>
      </CardContent>
    </Card>
  );
}
