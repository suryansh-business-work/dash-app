/** The days a report covers: the last week, month, quarter or year at a press, or a first and a last day. */
import { dates, FormDate, FormScope, FormSubmit, useSchemaForm } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Chip from '@mui/material/Chip';
import Stack from '@mui/material/Stack';
import type { ReactNode } from 'react';
import { windowSchema } from './schemas.ts';

const PRESETS: Array<[string, number]> = [['7 days', 7], ['30 days', 30], ['90 days', 90], ['1 year', 365]];

export type Period = { from: string; to: string };
export function lastDays(days: number): Period {
  const today = dates.todayKey();
  return { from: dates.addDays(today, 1 - days), to: today };
}

/** This month so far, or the whole of last month. */
export function month(which: 'this' | 'last'): Period {
  const today = dates.todayKey();
  const first = `${today.slice(0, 8)}01`;
  if (which === 'this') return { from: first, to: today };
  const to = dates.addDays(first, -1);
  return { from: `${to.slice(0, 8)}01`, to };
}

/** `children`: another choice next to the days. `months`: also a press for this month and for last month. */
export function PeriodPicker({ value, onChange, months = false, children }: Readonly<{ value: Period; onChange: (p: Period) => void; months?: boolean; children?: ReactNode }>) {
  const form = useSchemaForm(windowSchema, { defaultValues: value, onSubmit: onChange });
  const choose = (next: Period) => {
    form.reset(next);
    onChange(next);
  };
  const last = (days: number) => choose(lastDays(days));
  return (
    <>
      <Stack direction="row" role="group" aria-label="Last days" sx={{ flexWrap: 'wrap', gap: 1 }}>
        {PRESETS.map(([label, days]) => {
          const { from, to } = lastDays(days);
          const on = value.to === to && value.from === from;
          return <Chip key={days} label={label} variant={on ? 'filled' : 'outlined'} aria-pressed={on} onClick={() => last(days)} />;
        })}
        {months && (['this', 'last'] as const).map((which) => {
          const { from, to } = month(which);
          const on = value.to === to && value.from === from;
          return <Chip key={which} label={which === 'this' ? 'This month' : 'Last month'} variant={on ? 'filled' : 'outlined'} aria-pressed={on} onClick={() => choose(month(which))} />;
        })}
      </Stack>
      <FormScope value={form}>
        <Box component="form" noValidate onSubmit={form.submit} sx={{ display: 'grid', gap: 1.5, gridTemplateColumns: { xs: '1fr', sm: children ? '1fr 1fr 2fr auto' : '1fr 1fr auto' }, alignItems: 'start' }}>
          <FormDate name="from" label="From" size="small" />
          <FormDate name="to" label="To" size="small" />
          {children}
          <FormSubmit>Show</FormSubmit>
        </Box>
      </FormScope>
    </>
  );
}
