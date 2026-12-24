/**
 * The dashboard: what waits right now, and how a period went next to the days before it. A number opens the list it
 * counts, filtered the same way. It stays up to date by itself, and each person can arrange it.
 */
import { DashboardGrid, type DashboardWidget, PartsChart, ScrollBox, sectionPath, SectionHeader, TrendChart, useApi, useChoices, usePortal } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import ButtonBase from '@mui/material/ButtonBase';
import Chip from '@mui/material/Chip';
import Stack from '@mui/material/Stack';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableHead from '@mui/material/TableHead';
import TableRow from '@mui/material/TableRow';
import Typography from '@mui/material/Typography';
import { useState, type ReactNode } from 'react';
import { Link } from 'react-router-dom';
import { dashboardPath, type Board, type BoardTile, type Compare, type Count } from './api.ts';
import { Empty, Loading, Problem } from './common.tsx';
import { useLiveReload } from './live.ts';
import { lastDays, PeriodPicker } from './Period.tsx';

const WATCHED = ['tickets', 'callbacks', 'chats', 'problems', 'faq-submissions', 'sos-alerts'];
const PARTS = ['status', 'priority', 'category', 'channel'] as const;
const PART_TITLES = { status: 'Opened, by status', priority: 'Opened, by priority', category: 'Opened, by category', channel: 'Opened, by channel' };
const COMPARES: Array<[Compare, string]> = [['before', 'The days before'], ['year', 'The same days a year ago']];

/** "4.5 of 5", or a dash when nobody rated. */
export const stars = (average: number | null) => (average === null ? '—' : `${average} of 5`);

/** "5 stars", "1 star". */
export const starsLabel = (key: string) => (key === '1' ? '1 star' : `${key} stars`);

/** A part of a chart as it is written: its name, or "Not set" when it has none. */
const parts = (list: Count[], name: (key: string) => string) => list.map((p) => ({ label: name(p.key) || 'Not set', value: p.count }));

/** "45 min", "3.5 h", "2 days". */
export function long(minutes: number | null): string {
  if (minutes === null) return '—';
  const [n, unit] = minutes < 60 ? [minutes, 'min'] : minutes < 2880 ? [minutes / 60, 'h'] : [minutes / 1440, 'days'];
  return `${Math.round(n * 10) / 10} ${unit}`;
}

/** The same number in the days before, or a year earlier. */
export function compared(before: string, days: number, compare: Compare = 'before'): string {
  if (compare === 'year') return `${before} a year earlier`;
  return `${before} in the ${days === 1 ? 'day' : `${days} days`} before`;
}

function Tile({ label, value, hint, to }: Readonly<{ label: string; value: ReactNode; hint: string; to?: string | null }>) {
  const text = (
    <>
      <Typography variant="body2" color="text.secondary" component="span" sx={{ display: 'block' }}>{label}</Typography>
      <Typography component="span" sx={{ display: 'block', fontSize: '1.5rem', fontWeight: 650, lineHeight: 1.3 }}>{value}</Typography>
      <Typography variant="caption" color="text.secondary" component="span" sx={{ display: 'block' }}>{hint}</Typography>
    </>
  );
  const look = { border: 1, borderColor: 'divider', borderRadius: 1, p: 1.5, minWidth: 0, minHeight: 44, overflowWrap: 'anywhere' } as const;
  if (!to) return <Box role="listitem" sx={look}>{text}</Box>;
  return (
    <Box role="listitem" sx={{ minWidth: 0 }}>
      <ButtonBase component={Link} to={to} sx={{ ...look, display: 'block', width: '100%', height: '100%', textAlign: 'left', '&:hover, &:focus-visible': { bgcolor: 'action.hover' } }}>{text}</ButtonBase>
    </Box>
  );
}

const Tiles = ({ label, children }: Readonly<{ label: string; children: ReactNode }>) => (
  <Box role="list" aria-label={label} sx={{ display: 'grid', gap: 1, gridTemplateColumns: 'repeat(auto-fill, minmax(min(150px, 100%), 1fr))' }}>{children}</Box>
);

function Agents({ rows }: Readonly<{ rows: Board['agents'] }>) {
  if (!rows.length) return <Empty>No ticket with an assignee was resolved in this period.</Empty>;
  return (
    <ScrollBox label="Who resolved the most">
      <Table size="small" aria-label="Who resolved the most">
        <TableHead>
          <TableRow><TableCell>Colleague</TableCell>{['Resolved', 'Average rating', 'Time to resolve'].map((h) => <TableCell key={h} align="right">{h}</TableCell>)}</TableRow>
        </TableHead>
        <TableBody>
          {rows.map((a) => (
            <TableRow key={a.agent}>
              <TableCell sx={{ overflowWrap: 'anywhere' }}>{a.agent}</TableCell>
              <TableCell align="right">{a.resolved}</TableCell>
              <TableCell align="right">{a.rating === null ? '—' : `${a.rating} of 5 (${a.rated})`}</TableCell>
              <TableCell align="right">{long(a.solvingMinutes)}</TableCell>
            </TableRow>
          ))}
        </TableBody>
      </Table>
    </ScrollBox>
  );
}

function usePartNames() {
  const names = {
    status: useChoices('tickets', 'status'), priority: useChoices('tickets', 'priority'),
    category: useChoices('tickets', 'category'), channel: useChoices('tickets', 'channel'),
  };
  return (part: (typeof PARTS)[number], key: string) => names[part].label(key) || 'Not set';
}

export function Dashboard({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const [period, setPeriod] = useState(() => lastDays(30));
  const [compare, setCompare] = useState<Compare>('before');
  const { data, error, loading, reload } = useApi<Board>(dashboardPath(org.slug, period.from, period.to, compare));
  useLiveReload(WATCHED, reload);
  const partName = usePartNames();

  const widgets = (board: Board): DashboardWidget[] => {
    const link = (t: BoardTile) => t.section
      && `${sectionPath(org.slug, t.section)}?${new URLSearchParams(Object.entries(t.filters).map(([field, value]) => [`f.${field}`, value])).toString()}`;
    const { quality: q, before, days, daily } = board;
    const against = (text: string) => compared(text, days, board.compare);
    return [
      { id: 'now', title: 'Right now', w: 12, h: 5, render: () => <Tiles label="Right now">{board.now.map((t) => <Tile key={t.id} label={t.label} value={t.value} hint={t.hint} to={link(t)} />)}</Tiles> },
      {
        id: 'period', title: 'In this period', w: 12, h: 6,
        render: () => (
          <Tiles label="In this period">
            {board.period.map((t) => <Tile key={t.id} label={t.label} value={t.value} hint={against(String(t.before))} to={link(t)} />)}
            <Tile label="First reply on time" value={q.due ? `${q.onTime}%` : '—'} hint={against(before.due ? `${before.onTime}%` : 'None')} />
            <Tile label="Time to first reply" value={long(q.firstReplyMinutes)} hint={`Average of ${q.replied}. ${against(long(before.firstReplyMinutes))}`} />
            <Tile label="Time to resolve" value={long(q.solvingMinutes)} hint={against(long(before.solvingMinutes))} />
            <Tile label="Satisfied customers" value={q.rated ? `${q.satisfied}%` : '—'} hint={`4 or 5 stars, of ${q.rated} ratings. ${against(before.rated ? `${before.satisfied}%` : 'None')}`} />
            <Tile label="Average rating" value={stars(q.ratingAverage)} hint={against(stars(before.ratingAverage))} />
          </Tiles>
        ),
      },
      {
        id: 'daily', title: 'Tickets day by day', w: 12, h: 6,
        render: () => (
          <TrendChart
            title="Tickets day by day" labels={daily.map((d) => d.date)}
            series={[{ key: 'opened', label: 'Opened', data: daily.map((d) => d.opened) }, { key: 'resolved', label: 'Resolved', data: daily.map((d) => d.resolved) }]}
          />
        ),
      },
      {
        id: 'times', title: 'Reply and resolve time, by day opened', w: 12, h: 6,
        render: () => (
          <TrendChart
            title="Reply and resolve time, by day opened" description="Average minutes for the tickets opened on each day. A day with none shows 0."
            labels={daily.map((d) => d.date)}
            series={[{ key: 'first', label: 'First reply (min)', data: daily.map((d) => d.firstReplyMinutes ?? 0) }, { key: 'solving', label: 'Resolve (min)', data: daily.map((d) => d.solvingMinutes ?? 0) }]}
          />
        ),
      },
      {
        id: 'desk', title: 'Chats, callbacks and urgent alerts day by day', w: 12, h: 6,
        render: () => (
          <TrendChart
            title="Chats, callbacks and urgent alerts day by day" labels={daily.map((d) => d.date)}
            series={[{ key: 'chats', label: 'Chats started', data: daily.map((d) => d.chats) }, { key: 'callbacks', label: 'Callbacks asked', data: daily.map((d) => d.callbacks) }, { key: 'alerts', label: 'Urgent alerts', data: daily.map((d) => d.alerts) }]}
          />
        ),
      },
      ...PARTS.map((part): DashboardWidget => ({
        id: part, title: PART_TITLES[part], w: 6, h: 6,
        render: () => <PartsChart title={PART_TITLES[part]} parts={parts(q.parts[part], (key) => partName(part, key))} />,
      })),
      { id: 'rating', title: 'Rated, by stars', w: 6, h: 6, render: () => <PartsChart title="Rated, by stars" parts={parts(q.parts.rating, starsLabel)} /> },
      { id: 'problem', title: 'Problems reported, by category', w: 6, h: 6, render: () => <PartsChart title="Problems reported, by category" parts={parts(q.parts.problem, (key) => key)} /> },
      { id: 'agents', title: 'Who resolved the most', w: 12, h: 5, render: () => <Agents rows={board.agents} /> },
    ];
  };

  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="What needs someone now, and how support is doing. Press a number to see its list." />
      <PeriodPicker value={period} onChange={setPeriod} months />
      <Stack direction="row" role="group" aria-label="Compare with" sx={{ flexWrap: 'wrap', gap: 1, alignItems: 'center' }}>
        <Typography variant="body2" color="text.secondary">Compare with</Typography>
        {COMPARES.map(([key, label]) => <Chip key={key} label={label} variant={compare === key ? 'filled' : 'outlined'} aria-pressed={compare === key} onClick={() => setCompare(key)} />)}
      </Stack>
      {error && !data ? <Problem error={error} retry={reload} /> : loading && !data ? <Loading /> : data && <DashboardGrid dashboardId="support" exportName={title} widgets={widgets(data)} />}
    </Stack>
  );
}
