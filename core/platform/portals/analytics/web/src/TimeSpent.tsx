import { Card, DataTable, SectionHeader, Stat, usePortal, useApi, type DataColumn } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { analyticsApi, type TimeSpentAnswer, type TimeSpentUser } from './api.ts';
import { formatDuration, personLabel } from './format.ts';
import { PageChart } from './PageChart.tsx';
import { PeriodBar, usePeriod } from './Period.tsx';
import { Profile } from './Person.tsx';
import { grid, halves, Loaded } from './Shared.tsx';

const BANDS: Record<string, string> = {
  'under-1m': 'Under 1 min',
  '1m-5m': '1–5 min',
  '5m-15m': '5–15 min',
  '15m-30m': '15–30 min',
  '30m-60m': '30–60 min',
  'over-60m': 'Over an hour',
};
const minutes = (ms: number[]) => ms.map((v) => Math.round(v / 6000) / 10);

const COLUMNS: Array<DataColumn<TimeSpentUser>> = [
  { field: 'actor', header: 'Who', hideable: false, value: (u) => personLabel(u.actor) },
  { field: 'totalTimeMs', header: 'Total', type: 'number', filterable: false, render: (u) => formatDuration(u.totalTimeMs) },
  { field: 'activeDays', header: 'Active days', type: 'number' },
  { field: 'avgDailyMs', header: 'Per active day', type: 'number', filterable: false, render: (u) => formatDuration(u.avgDailyMs) },
  { field: 'avgMonthlyMs', header: 'Per month', type: 'number', filterable: false, render: (u) => formatDuration(u.avgMonthlyMs) },
  { field: 'sessions', header: 'Sessions', type: 'number' },
  { field: 'avgSessionMs', header: 'Average session', type: 'number', filterable: false, render: (u) => formatDuration(u.avgSessionMs) },
  { field: 'lastSeenAt', header: 'Last seen', type: 'datetime', value: (u) => new Date(u.lastSeenAt).toISOString() },
];

/** Time spent: how long people keep the apps in front, per day, per person and per platform. */
export function TimeSpent({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const { period, setPeriod, query } = usePeriod();
  const [open, setOpen] = useState<string | null>(null);
  const state = useApi<TimeSpentAnswer>(`${analyticsApi(org.slug, 'time-spent')}?${query}`);
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="Time the apps were in front, from sessions. Background time is not counted." actions={<PeriodBar value={period} onChange={setPeriod} platforms />} />
      <Loaded state={state}>
        {({ timeSpent: t }) => t.sessions === 0 ? (
          <Typography variant="body2" color="text.secondary">No sessions in this period.</Typography>
        ) : (
          <Stack spacing={2}>
            <Box sx={grid}>
              <Stat label="Total time" value={formatDuration(t.totalTimeMs)} hint={`${t.sessions.toLocaleString()} sessions`} />
              <Stat label="Per person" value={formatDuration(t.avgPerUserMs)} hint={`${t.activeUsers.toLocaleString()} people`} />
              <Stat label="Per person per active day" value={formatDuration(t.avgDailyPerUserMs)} />
              <Stat label="Per person per month" value={formatDuration(t.avgMonthlyPerUserMs)} />
              <Stat label="Average session" value={formatDuration(t.avgSessionMs)} hint={t.avgDaysActive === null ? undefined : `Active ${t.avgDaysActive} days on average`} />
            </Box>
            <Box sx={halves}>
              <PageChart title="Time in the apps (minutes)" labels={t.buckets} series={[{ key: 'total', label: 'Total', data: minutes(t.totalSeries) }]} />
              <PageChart title="Daily time per person (minutes)" labels={t.buckets} series={[{ key: 'avg', label: 'Per person', data: minutes(t.avgDailySeries) }]} />
              <PageChart title="People by daily time" type="bar" axis="category" labels={t.dailyBands.map((b) => BANDS[b.key] ?? b.key)} series={[{ key: 'days', label: 'Person-days', data: t.dailyBands.map((b) => b.count) }]} />
              <PageChart title="Time by platform (minutes)" type="doughnut" axis="category" labels={t.platforms.map((p) => p.key || 'Not given')} series={[{ key: 'p', label: 'Minutes', data: minutes(t.platforms.map((p) => p.timeMs)) }]} />
            </Box>
            <Card title="People who spent the most time">
              <DataTable<TimeSpentUser>
                tableId="analytics-time-spent"
                ariaLabel="People who spent the most time"
                columns={COLUMNS}
                rows={t.users}
                getRowId={(u) => u.actor}
                rowLabel={(u) => personLabel(u.actor)}
                onRowClick={(u) => setOpen(u.actor)}
                defaultPageSize={10}
                searchPlaceholder="Find a person"
                savedViews={false}
                exportFormats={[]}
              />
            </Card>
          </Stack>
        )}
      </Loaded>
      {open && <Profile actor={open} onClose={() => setOpen(null)} onDeleted={state.reload} />}
    </Stack>
  );
}
