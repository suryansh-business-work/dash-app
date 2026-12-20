/** How joining goes: what came in, where it stands, how long a decision takes, what is late and today's meetings. */
import { Card, DayBars, formatDate, formatDateTime, Stat, StatusChip, type Tone, useApi, usePortal } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import MenuItem from '@mui/material/MenuItem';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { Bars } from '../Bars.tsx';
import { Loading, Problem, text } from '../common.tsx';
import { figuresPath, type Figures } from './api.ts';
import { STATUS } from './status.tsx';

/** "5 hours", "3 days". */
export function took(hours: number | null): string {
  if (hours === null) return '—';
  return hours < 48 ? `${hours} hours` : `${Math.round(hours / 24)} days`;
}

const MEETING: Record<string, [string, Tone]> = { pending: ['Not confirmed', 'warn'], confirmed: ['Confirmed', 'info'], completed: ['Done', 'good'], 'no-show': ['Did not come', 'bad'] };

function Meetings({ of: { items, total } }: Readonly<{ of: Figures['meetings'] }>) {
  if (!total) return <Typography color="text.secondary">No meetings today. They come from Bookings.</Typography>;
  return (
    <Stack component="ul" spacing={1} sx={{ m: 0, p: 0, listStyle: 'none' }}>
      {items.map((m, i) => {
        const [label, tone] = MEETING[m.status] ?? [m.status, 'neutral'];
        return (
          <Stack component="li" key={`${m.at}${i}`} direction="row" spacing={1} sx={{ flexWrap: 'wrap', alignItems: 'center' }}>
            <Typography sx={{ fontWeight: 600 }}>{formatDateTime(m.at)}</Typography>
            <Typography sx={{ overflowWrap: 'anywhere' }}>{[m.what, m.name].filter(Boolean).join(' · ')}</Typography>
            <StatusChip label={label} tone={tone} />
          </Stack>
        );
      })}
      {total > items.length && <Typography component="li" color="text.secondary">And {total - items.length} more.</Typography>}
    </Stack>
  );
}

export function Joining() {
  const { org } = usePortal();
  const [days, setDays] = useState('30');
  const { data, error, reload } = useApi<Figures>(figuresPath(org.slug, days));
  if (!data) return error ? <Problem error={error} retry={reload} /> : <Loading />;
  const stages = Object.entries(STATUS).map(([key, [label]]) => ({ label, count: data.stages[key] ?? 0 })).filter((b) => b.count > 0);
  return (
    <Stack spacing={2}>
      <TextField select label="Days" value={days} onChange={text(setDays)} sx={{ maxWidth: 200 }}>
        {['7', '30', '90', '365'].map((d) => <MenuItem key={d} value={d}>{`Last ${d} days`}</MenuItem>)}
      </TextField>
      <Box sx={{ display: 'grid', gap: 2, gridTemplateColumns: 'repeat(auto-fit, minmax(150px, 1fr))' }}>
        <Stat label="Applications" value={data.came} />
        <Stat label="Approved" value={data.approvedPercent === null ? '—' : `${data.approvedPercent}%`} hint="Of those decided" />
        <Stat label="Time to decide" value={took(data.hoursToDecide)} hint="Half are faster" />
        <Stat label="Late now" value={data.late} hint="Requests of any kind" />
        <Stat label="Meetings today" value={data.meetings.total} hint={`${data.meetings.left} still to come`} />
      </Box>
      <Card title="Today's meetings">
        <Meetings of={data.meetings} />
      </Card>
      <Card title="Applications by day">
        <DayBars label="Applications by day" bars={data.byDay.map((d) => ({ key: d.day, text: `${formatDate(d.day)}: ${d.count}`, parts: [{ value: d.count, color: 'primary.main' }] }))} />
      </Card>
      <Stack direction={{ xs: 'column', md: 'row' }} spacing={2}>
        <Bars title="Where they stand" bars={stages} total={data.came} empty="No applications in these days." />
        <Bars title="What they apply as" bars={data.kinds} total={data.came} empty="No applications in these days." />
      </Stack>
    </Stack>
  );
}
