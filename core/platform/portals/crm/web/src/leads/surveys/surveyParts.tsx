/** Shared by the survey dashboard and the insights of one survey: the period, the tiles and the charts. */
import { Card, Empty, Stat, TrendChart } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import { useState, type ReactNode } from 'react';
import { percent } from '../../api.ts';
import { useParam } from '../../common.tsx';
import { filterErrors } from '../reports/api.ts';
import { RangeFilter } from '../reports/HomeDashboard.tsx';
import { deviceLabel, sourceLabel, timeText, type Group, type Period, type SurveyTrend, type Totals } from './openApi.ts';

/** The period in the address bar, its picker, and null while a custom one is not complete. */
export function usePeriod(): [Period | null, ReactNode] {
  const [param, setRange] = useParam('range');
  const range = param || 'month';
  const [from, setFrom] = useState('');
  const [to, setTo] = useState('');
  const ready = range !== 'custom' || (from !== '' && to !== '' && Object.keys(filterErrors({ from, to })).length === 0);
  const picker = (
    <>
      <RangeFilter range={range} from={from} to={to} onRange={(v) => setRange(v === 'month' ? null : v)} onFrom={setFrom} onTo={setTo} />
      {!ready && <Empty>Pick a From and To day for a custom range.</Empty>}
    </>
  );
  return [ready ? { range, from, to } : null, picker];
}

export function Partial({ partial, most }: Readonly<{ partial: boolean; most: number }>) {
  return partial ? <Alert severity="info">Only the newest {most.toLocaleString()} visits of this period are counted. Pick a shorter one for exact numbers.</Alert> : null;
}

export function Tiles({ totals: t, verified }: Readonly<{ totals: Totals; verified: boolean }>) {
  return (
    <Box sx={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fill, minmax(150px, 1fr))', gap: 1.5 }}>
      <Stat label="Opened" value={t.views} />
      <Stat label="Started" value={t.starts} hint={`${percent(t.startRate)} of who opened it`} />
      <Stat label="Sent" value={t.completions} hint={`${percent(t.completionRate)} of who started`} />
      {verified && <Stat label="Proven addresses" value={t.verified} hint={`${t.waiting} still wait for their code`} />}
      <Stat label="Average time" value={timeText(t.averageSeconds)} hint="From the first answer to sending." />
    </Box>
  );
}

const PER: Record<SurveyTrend['bucket'], string> = { DAY: 'per day', WEEK: 'per week (from Monday)', MONTH: 'per month' };

export function TrendCard({ trend }: Readonly<{ trend: SurveyTrend }>) {
  const { points } = trend;
  const title = `Opened, started and sent ${PER[trend.bucket]}`;
  return (
    <Card>
      <TrendChart title={title} labels={points.map((p) => p.period)} series={[
        { key: 'completions', label: 'Sent', data: points.map((p) => p.completions) },
        { key: 'starts', label: 'Started', data: points.map((p) => p.starts) },
        { key: 'views', label: 'Opened', data: points.map((p) => p.views) },
      ]} />
    </Card>
  );
}

/** Where people came from and what they answered on. */
export function GroupCards({ sources, devices }: Readonly<{ sources: Group[]; devices: Group[] }>) {
  const chart = (title: string, rows: Group[], label: (key: string) => string) => (
    <Card>
      <TrendChart title={title} type="bar" axis="category" labels={rows.map((r) => label(r.key))} series={[
        { key: 'completions', label: 'Sent', data: rows.map((r) => r.completions) }, { key: 'views', label: 'Opened', data: rows.map((r) => r.views) },
      ]} />
    </Card>
  );
  return (
    <Box sx={{ display: 'grid', gridTemplateColumns: { xs: 'minmax(0, 1fr)', md: 'repeat(2, minmax(0, 1fr))' }, gap: 2 }}>
      {chart('Where people came from', sources, sourceLabel)}
      {chart('What people answered on', devices, deviceLabel)}
    </Box>
  );
}
