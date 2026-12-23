/** Who joined, left and used DashApp in a period, next to the one before it, the targets and the cities. */
import { Card, sectionPath, Stat, TrendChart, useApi, usePortal } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Link from '@mui/material/Link';
import MenuItem from '@mui/material/MenuItem';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useState, type ReactNode } from 'react';
import { Link as RouterLink } from 'react-router-dom';
import { memberStatsPath, type MemberStats } from './api.ts';
import { Bars } from './Bars.tsx';
import { CityMap } from './CityMap.tsx';
import { Loading, Problem } from './common.tsx';

const PERIODS = [{ value: 7, label: 'Last 7 days' }, { value: 30, label: 'Last 30 days' }, { value: 90, label: 'Last 90 days' }, { value: 365, label: 'Last year' }];
const TILES = { display: 'grid', gap: 2, gridTemplateColumns: { xs: 'repeat(2, 1fr)', md: 'repeat(4, 1fr)' } };

/** "4 more than in the 30 days before". */
export function compared(now: number, before: number, days: number): string {
  const more = now - before;
  if (more === 0) return `The same as in the ${days} days before`;
  return `${Math.abs(more)} ${more > 0 ? 'more' : 'fewer'} than in the ${days} days before`;
}

/** The share of the members who were here, as a whole percent. */
export const share = ({ active, members }: Pick<MemberStats, 'active' | 'members'>) => (members === 0 ? 0 : Math.min(100, Math.round((active / members) * 100)));

export function MemberTrends() {
  const { org } = usePortal();
  const [days, setDays] = useState(30);
  const stats = useApi<MemberStats>(memberStatsPath(org.slug, days));
  const s = stats.data;
  return (
    <Stack spacing={2}>
      <Stack direction={{ xs: 'column', sm: 'row' }} spacing={1.5} sx={{ justifyContent: 'space-between', alignItems: { sm: 'center' } }}>
        <Typography component="h2" variant="h6">Who comes and goes</Typography>
        <TextField select size="small" label="Period" value={days} onChange={(e) => setDays(Number(e.target.value))} sx={{ minWidth: 180 }}>
          {PERIODS.map((p) => <MenuItem key={p.value} value={p.value}>{p.label}</MenuItem>)}
        </TextField>
      </Stack>
      {stats.error ? <Problem error={stats.error} retry={stats.reload} /> : s ? <Figures s={s} days={days} /> : <Loading />}
    </Stack>
  );
}

function Figures({ s, days }: Readonly<{ s: MemberStats; days: number }>) {
  const { org } = usePortal();
  const percent = share(s);
  const targets = [
    s.targets.members && { label: 'Members', now: s.members, goal: s.targets.members, unit: '' },
    s.targets.active && { label: 'Active in the period', now: percent, goal: s.targets.active, unit: '%' },
  ].filter((t) => t !== null && t !== 0);
  const settings: ReactNode = <Link component={RouterLink} to={sectionPath(org.slug, 'app-settings')}>App settings</Link>;
  return (
    <>
      <Box sx={TILES}>
        <Stat label="Joined" value={s.joined} hint={compared(s.joined, s.previous.joined, days)} />
        <Stat label="Left or suspended" value={s.left} hint={compared(s.left, s.previous.left, days)} />
        <Stat label="Active" value={`${s.active} (${percent}%)`} hint={compared(s.active, s.previous.active, days)} />
        <Stat label="Here today" value={s.activeToday} />
      </Box>
      {s.undated > 0 && <Typography variant="body2" color="text.secondary">{`${s.undated} of ${s.members} members have no "Joined on" date, so they are not counted as joined.`}</Typography>}
      <Box sx={{ display: 'grid', gap: 2, gridTemplateColumns: { xs: 'minmax(0, 1fr)', md: 'repeat(2, minmax(0, 1fr))' } }}>
        <TrendChart title="Joined and left" type="bar" labels={s.days} series={[{ key: 'joined', label: 'Joined', data: s.trend.joined }, { key: 'left', label: 'Left or suspended', data: s.trend.left }]} />
        <TrendChart title="People here, by day" labels={s.days} series={[{ key: 'active', label: 'People', data: s.trend.active }]} />
      </Box>
      <Stack direction={{ xs: 'column', md: 'row' }} spacing={2} sx={{ alignItems: 'flex-start' }}>
        <Box sx={{ flex: 1, width: '100%' }}>
          <Card title="Targets">
            <Stack spacing={1.5}>
              {targets.map((t) => (
                <Stack key={t.label} direction="row" sx={{ justifyContent: 'space-between' }}>
                  <Typography variant="body2">{t.label}</Typography>
                  <Typography variant="body2" sx={{ fontWeight: 600 }}>{`${t.now}${t.unit} of ${t.goal}${t.unit}: ${t.now >= t.goal ? 'reached' : `${t.goal - t.now}${t.unit} to go`}`}</Typography>
                </Stack>
              ))}
              <Typography variant="body2" color="text.secondary">{targets.length === 0 ? 'No targets yet. Set them in ' : 'Change them in '}{settings}.</Typography>
            </Stack>
          </Card>
        </Box>
        <Bars title="Cities" bars={s.cities} total={s.members} empty="Nobody gave a city yet." />
      </Stack>
      {s.map.length > 0 && <CityMap cities={s.map} />}
    </>
  );
}
