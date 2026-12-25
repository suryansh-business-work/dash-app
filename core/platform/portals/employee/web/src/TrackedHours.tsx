/** Tracked hours: what the Time Tracker counted for me, a month at a time, next to what was expected. */
import { Card, DataTable, dates, formatDate, formatMoney, SectionHeader, Stat, useApi, useParam, usePortal, type DataColumn } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import { Loaded } from './common.tsx';
import { trackedPath, type Minutes, type TrackedMonth } from './desk.ts';

/** "7 h 30 min", "45 min", "8 h". */
export function hoursText(minutes: number): string {
  const all = Math.round(minutes);
  const h = Math.floor(all / 60);
  const m = all % 60;
  return [h > 0 && `${h} h`, (m > 0 || h === 0) && `${m} min`].filter(Boolean).join(' ');
}

type Day = TrackedMonth['days'][number];
const minutes = (field: keyof Minutes, header: string): DataColumn<Day> => ({ field, header, type: 'number', align: 'right', render: (d) => hoursText(d[field]) });
const COLUMNS: DataColumn<Day>[] = [
  { field: 'day', header: 'Day', type: 'date', hideable: false, render: (d) => formatDate(d.day) },
  minutes('workedMinutes', 'Worked'), minutes('targetMinutes', 'Expected'), minutes('activeMinutes', 'At the computer'),
  minutes('offComputerMinutes', 'Away from the computer'), minutes('idleMinutes', 'Idle'),
];

function Totals({ total: t, earned }: Readonly<{ total: Minutes; earned: TrackedMonth['earned'] }>) {
  const left = t.targetMinutes - t.workedMinutes;
  const hint = t.targetMinutes > 0 ? (left > 0 ? `${hoursText(left)} less than expected` : 'As expected or more') : undefined;
  return (
    <Box sx={{ display: 'grid', gap: 1.5, gridTemplateColumns: 'repeat(auto-fit, minmax(160px, 1fr))' }}>
      <Stat label="Worked" value={hoursText(t.workedMinutes)} hint={hint} />
      {earned && <Stat label="Earned" value={formatMoney(earned.amount, earned.currency)} hint={`${formatMoney(earned.rate, earned.currency)} an hour`} />}
      <Stat label="Expected" value={hoursText(t.targetMinutes)} />
      <Stat label="Away from the computer" value={hoursText(t.offComputerMinutes)} />
      <Stat label="Idle" value={hoursText(t.idleMinutes)} />
    </Box>
  );
}

export function TrackedHours({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const [asked, setMonth] = useParam('month');
  const now = dates.monthOf(dates.todayKey());
  const month = asked && dates.parseMonth(asked) ? asked : now;
  const state = useApi<TrackedMonth>(trackedPath(org.slug, month));
  return (
    <Stack spacing={2}>
      <SectionHeader
        title={title} description="The hours the Time Tracker counted for you. Only you, HR and whoever runs the tracker see them."
        actions={state.data?.details ? <Button color="inherit" variant="outlined" href={state.data.details}>Open the Time Tracker</Button> : undefined}
      />
      <TextField
        type="month" label="Month" value={month} sx={{ maxWidth: 220 }} onChange={(e) => setMonth(e.target.value || null)}
        slotProps={{ inputLabel: { shrink: true }, htmlInput: { max: now } }}
      />
      <Loaded state={state}>
        {(m) => (
          <Stack spacing={2}>
            <Totals total={m.total} earned={m.earned} />
            {m.days.some((d) => d.day === m.today) && <Alert severity="info">Today still counts, and changes as you work.</Alert>}
            <Card title={dates.formatMonth(m.month)}>
              <DataTable tableId="tracked-hours" ariaLabel="Tracked days" columns={COLUMNS} rows={m.days} getRowId={(d) => d.day} savedViews={false} emptyText="Nothing was tracked this month." />
            </Card>
          </Stack>
        )}
      </Loaded>
    </Stack>
  );
}
