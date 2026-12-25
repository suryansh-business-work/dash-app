/**
 * The campaign dashboard: the figures of a range next to the one before, what runs, what needs a look and who has
 * how much to do. Everybody arranges the cards for themselves.
 */
import { DashboardGrid, formatDateTime, formatMoney, Stat, TrendChart, useApi, usePortal, type DashboardWidget } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import List from '@mui/material/List';
import ListItem from '@mui/material/ListItem';
import ListItemButton from '@mui/material/ListItemButton';
import ListItemText from '@mui/material/ListItemText';
import MenuItem from '@mui/material/MenuItem';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { addDays, Empty, Loading, Problem, Status, today } from '../common.tsx';
import { dashboardPath, type CampaignCard, type Dashboard as Data } from './api.ts';
import { channelName, percent } from './parts.tsx';
import { TopLinks, Workload } from './TeamWidgets.tsx';

const WEEKDAYS = ['Monday', 'Tuesday', 'Wednesday', 'Thursday', 'Friday', 'Saturday', 'Sunday'];

/** "+12 from the days before". */
export const change = (now: number, was: number, unit = ''): string => {
  const d = Math.round((now - was) * 10) / 10;
  return d === 0 ? 'Same as the days before' : `${d > 0 ? '+' : ''}${d}${unit} from the days before`;
};

/** What is wrong with two dates of one's own, as the server says it. */
export function datesProblem(from: string, to: string): string | null {
  if (!from || !to) return 'Pick both dates';
  if (from > to) return 'The first date comes after the last one';
  return addDays(from, 365) < to ? 'Pick at most 366 days' : null;
}

export function Dashboard({ onOpen }: Readonly<{ onOpen: (id: string) => void }>) {
  const { org } = usePortal();
  const [days, setDays] = useState(30);
  const [own, setOwn] = useState({ from: addDays(today(), -29), to: today() });
  // Zero days stand for dates of one's own.
  const from = days ? addDays(today(), 1 - days) : own.from;
  const to = days ? today() : own.to;
  const problem = datesProblem(from, to);
  const board = useApi<Data>(problem ? null : dashboardPath(org.slug, from, to));
  const d = board.data;
  const period = (
    <TextField select label="Period" value={days} onChange={(e) => setDays(Number(e.target.value))} size="small" sx={{ width: 180 }}>
      {[7, 30, 90].map((n) => <MenuItem key={n} value={n}>Last {n} days</MenuItem>)}
      <MenuItem value={0}>Own dates</MenuItem>
    </TextField>
  );
  return (
    <Stack spacing={2}>
      {days === 0 && (
        <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap', alignItems: 'flex-start' }}>
          <TextField type="date" label="From" value={own.from} onChange={(e) => setOwn({ ...own, from: e.target.value })} size="small" error={Boolean(problem)} helperText={problem} slotProps={{ inputLabel: { shrink: true } }} />
          <TextField type="date" label="To" value={own.to} onChange={(e) => setOwn({ ...own, to: e.target.value })} size="small" error={Boolean(problem)} slotProps={{ inputLabel: { shrink: true } }} />
        </Stack>
      )}
      {board.error && <Problem error={board.error} retry={board.reload} />}
      {!d && board.loading && <Loading />}
      {d ? <DashboardGrid dashboardId="marketing-campaigns" title={period} widgets={widgetsOf(d, onOpen)} exportName="Campaigns" /> : period}
    </Stack>
  );
}

function widgetsOf(d: Data, onOpen: (id: string) => void): DashboardWidget[] {
  const cards = (id: string, title: string, items: CampaignCard[], empty: string): DashboardWidget => ({
    id, title, w: 6, h: 3, minW: 3, minH: 2, render: () => <Cards items={items} empty={empty} onOpen={onOpen} />,
  });
  return [
    {
      id: 'figures', title: 'Key numbers', w: 12, h: 4, minW: 4, minH: 2, render: () => (
        <Box sx={{ display: 'grid', gap: 2, gridTemplateColumns: 'repeat(auto-fit, minmax(min(100%, 220px), 1fr))' }}>
          <Stat label="People reached" value={d.totals.reached} hint={change(d.totals.reached, d.previous.reached)} />
          <Stat label="Open rate" value={percent(d.totals.openRate)} hint={change(d.totals.openRate, d.previous.openRate, ' points')} />
          <Stat label="Click rate" value={percent(d.totals.clickRate)} hint={change(d.totals.clickRate, d.previous.clickRate, ' points')} />
          <Stat label="Results" value={d.totals.converted} hint="People who bought something or became a lead" />
          <Stat label="Revenue" value={formatMoney(d.totals.revenue)} hint={`${formatMoney(d.previous.revenue)} in the days before`} />
          <Stat label="Unsubscribed" value={d.totals.unsubscribed} hint={`${d.totals.failed} messages failed`} />
        </Box>
      ),
    },
    cards('attention', 'Needs a look', d.attention, 'Nothing is paused, failed or waiting for approval.'),
    cards('running', 'Running now', d.running, 'No campaign is running.'),
    cards('upcoming', 'Coming up', d.upcoming, 'Nothing is scheduled.'),
    cards('drafts', 'Drafts', d.drafts, 'No drafts.'),
    { id: 'workload', title: 'Team workload', w: 12, h: 4, minW: 4, minH: 2, render: () => <Workload /> },
    {
      id: 'days', title: 'Day by day', w: 12, h: 6, minW: 4, minH: 3, render: () => (d.totals.reached === 0 ? <Empty>No campaign reached anyone in these days.</Empty> : (
        <TrendChart
          title="People reached, day by day"
          labels={d.days.map((x) => x.day)}
          series={[
            { key: 'reached', label: 'Reached', data: d.days.map((x) => x.reached) },
            { key: 'opened', label: 'Opened', data: d.days.map((x) => x.opened) },
            { key: 'clicked', label: 'Clicked', data: d.days.map((x) => x.clicked) },
          ]}
        />
      )),
    },
    {
      id: 'best', title: 'Best campaigns', w: 6, h: 4, minW: 3, minH: 2, render: () => (d.best.length === 0 ? <Empty>No campaign to compare in these days.</Empty> : (
        <List dense disablePadding>
          {d.best.map((b) => (
            <ListItem key={b.id} disablePadding>
              <ListItemButton onClick={() => onOpen(b.id)}>
                <ListItemText primary={b.name} secondary={`${channelName(b.channel)} · ${b.reached} reached · ${percent(b.openRate)} opened · ${percent(b.clickRate)} clicked${b.revenue > 0 ? ` · ${formatMoney(b.revenue)}` : ''}`} />
              </ListItemButton>
            </ListItem>
          ))}
        </List>
      )),
    },
    {
      id: 'channels', title: 'By channel', w: 6, h: 4, minW: 3, minH: 2, render: () => (d.channels.length === 0 ? <Empty>Nothing was sent in these days.</Empty> : d.channels.map((c) => (
        <Typography key={c.channel} variant="body2">{channelName(c.channel)}: {c.reached} reached, {percent(c.openRate)} opened, {percent(c.clickRate)} clicked</Typography>
      ))),
    },
    { id: 'links', title: 'Most clicked links', w: 6, h: 4, minW: 3, minH: 2, render: () => <TopLinks /> },
    { id: 'hours', title: 'When people open and click', w: 6, h: 4, minW: 4, minH: 2, render: () => <Heat rows={d.heat} /> },
  ];
}

function Cards({ items, empty, onOpen }: Readonly<{ items: CampaignCard[]; empty: string; onOpen: (id: string) => void }>) {
  return (
    <>
      {items.length === 0 && <Typography variant="body2" color="text.secondary">{empty}</Typography>}
      <List dense disablePadding>
        {items.map((c) => (
          <ListItem key={c.id} disablePadding>
            <ListItemButton onClick={() => onOpen(c.id)}>
              <ListItemText primary={c.name} secondary={c.error ?? (c.scheduledAt ? `${channelName(c.channel)} · ${formatDateTime(c.scheduledAt)}` : channelName(c.channel))} />
              <Status value={c.status} />
            </ListItemButton>
          </ListItem>
        ))}
      </List>
    </>
  );
}

/** When people open and click: a darker cell is a busier hour; the busiest one is also said in words. */
function Heat({ rows }: Readonly<{ rows: number[][] }>) {
  const top = Math.max(...rows.flat());
  if (top === 0) return <Empty>Nobody opened or clicked in these days.</Empty>;
  const day = rows.findIndex((r) => r.includes(top));
  const hour = rows[day]!.indexOf(top);
  return (
    <>
      <Typography variant="body2" sx={{ mb: 1 }}>Busiest: {WEEKDAYS[day]} at {hour}:00.</Typography>
      <Box sx={{ overflowX: 'auto' }}>
        <Box component="table" aria-label="Opens and clicks by weekday and hour" sx={{ borderSpacing: 2, minWidth: 560, width: '100%', '& th': { fontSize: 13, fontWeight: 400, textAlign: 'left' } }}>
          <thead>
            <tr><th /><>{rows[0]!.map((_, h) => <th key={h} scope="col">{h % 6 === 0 ? `${h}:00` : ''}</th>)}</></tr>
          </thead>
          <tbody>
            {rows.map((r, i) => (
              <tr key={WEEKDAYS[i]}>
                <th scope="row">{WEEKDAYS[i]!.slice(0, 3)}</th>
                {r.map((n, h) => (
                  <Box
                    key={h}
                    component="td"
                    title={`${WEEKDAYS[i]} ${h}:00, ${n}`}
                    sx={{ height: 18, borderRadius: 0.5, bgcolor: n === 0 ? 'action.hover' : `color-mix(in srgb, var(--dash-success) ${Math.round(20 + (n / top) * 80)}%, transparent)` }}
                  />
                ))}
              </tr>
            ))}
          </tbody>
        </Box>
      </Box>
    </>
  );
}
