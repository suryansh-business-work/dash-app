import { Alert, Button, Checkbox, FormControlLabel, Stack, Typography } from '@mui/material';
import { yupResolver } from '@hookform/resolvers/yup';
import { useCallback, useState } from 'react';
import { useForm } from 'react-hook-form';
import type { Attendance } from '../../shared/api.ts';
import { forms } from '../../shared/commands.ts';
import { t } from '../../shared/texts.ts';
import { useApp, useCall, useLoad } from '../bridge.tsx';
import { timeOf } from '../format.ts';
import { Field, useSubmit } from '../kit/form.tsx';
import { ErrorLine, Loading, Section } from '../kit/layout.tsx';

/** The mark of the day, where the organization asks for it. Recording waits for it. */
export function AttendanceCard() {
  const { today } = useApp();
  const call = useCall();
  const attendance = useLoad(useCallback(() => call('attendance.get'), [call]), Number(today!.present));
  const [open, setOpen] = useState(false);
  const [noPlace, setNoPlace] = useState(false);
  if (attendance.data && !attendance.data.asked) return null;
  const done = (placed: boolean) => {
    setNoPlace(!placed);
    setOpen(false);
    attendance.reload();
  };
  return (
    <Section title={t('attendance.title')}>
      <Loading from={attendance}>
        {(data) => (
          <Stack spacing={2}>
            {noPlace && <Alert severity="info">{t('attendance.noPlace')}</Alert>}
            {data.marked && !open ? <Marked attendance={data} onChange={() => setOpen(true)} /> : <MarkForm attendance={data} onDone={done} onCancel={open ? () => setOpen(false) : null} />}
          </Stack>
        )}
      </Loading>
    </Section>
  );
}

function Marked({ attendance: { mark }, onChange }: Readonly<{ attendance: Attendance; onChange: () => void }>) {
  const zone = useApp().account!.person.timeZone;
  return (
    <Stack direction="row" sx={{ flexWrap: 'wrap', gap: 2, alignItems: 'center', justifyContent: 'space-between' }}>
      <Typography sx={{ minWidth: 0 }}>{mark ? [t('attendance.marked', { time: timeOf(mark.at, zone), status: mark.label }), mark.note].filter(Boolean).join('. ') : t('attendance.bySession')}</Typography>
      <Button size="small" onClick={onChange}>{t('attendance.change')}</Button>
    </Stack>
  );
}

function MarkForm({ attendance: { mark, statuses, place }, onDone, onCancel }: Readonly<{ attendance: Attendance; onDone: (placed: boolean) => void; onCancel: (() => void) | null }>) {
  const call = useCall();
  const form = useForm({ resolver: yupResolver(forms.attendance()), defaultValues: { status: mark?.status ?? '', note: mark?.note ?? '', place: false }, mode: 'onTouched' });
  const { onSubmit, error, busy } = useSubmit(form, async (values) => {
    const { placed } = await call('attendance.mark', values);
    onDone(placed || !values.place);
  });
  return (
    <Stack component="form" noValidate spacing={2.5} aria-label={t('attendance.title')} onSubmit={(event) => void onSubmit(event)}>
      <Typography variant="body2" sx={{ color: 'text.secondary' }}>{t('attendance.text')}</Typography>
      <Field form={form} name="status" label={t('attendance.status')} options={[{ value: '', label: t('attendance.choose') }, ...statuses]} />
      <Field form={form} name="note" label={t('attendance.note')} hint={t('away.optional')} multiline minRows={2} maxRows={6} />
      {place && <FormControlLabel control={<Checkbox {...form.register('place')} />} label={t('attendance.place')} />}
      <ErrorLine text={error} />
      <Stack direction="row" spacing={1.5}>
        <Button type="submit" variant="contained" loading={busy}>{t('attendance.mark')}</Button>
        {onCancel && <Button onClick={onCancel}>{t('app.cancel')}</Button>}
      </Stack>
    </Stack>
  );
}
