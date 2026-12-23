import { Card, DataTable, SectionHeader, sectionPath, StatusChip, usePortal, useApi, type DataColumn } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Chip from '@mui/material/Chip';
import Link from '@mui/material/Link';
import MenuItem from '@mui/material/MenuItem';
import Stack from '@mui/material/Stack';
import Tab from '@mui/material/Tab';
import Tabs from '@mui/material/Tabs';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { Link as RouterLink } from 'react-router-dom';
import { analyticsApi, type Dimension, type Group, type TrafficAnswer } from './api.ts';
import { formatFigure, originLabel } from './format.ts';
import { PageChart } from './PageChart.tsx';
import { PeriodBar, usePeriod } from './Period.tsx';
import { halves, Loaded, TileGrid, Truncated } from './Shared.tsx';
import { WorldMap } from './WorldMap.tsx';

/** The groupings, by what a person wants to know. */
const VIEWS: Array<[string, Array<[Dimension, string]>]> = [
  ['Where from', [['channel', 'Channel'], ['source', 'Source'], ['referrer', 'Referring website']]],
  ['Campaigns', [['campaign', 'Campaign'], ['medium', 'Medium'], ['term', 'Term'], ['content', 'Content']]],
  ['First page', [['landing', 'First page']]],
  ['Places', [['country', 'Country'], ['language', 'Language']]],
  ['Devices', [['device', 'Device'], ['os', 'System'], ['browser', 'Browser']]],
];
const NAMES = Object.fromEntries(VIEWS.flatMap(([, list]) => list)) as Record<Dimension, string>;
/** How the server filters visits that never told. */
const NOT_KNOWN = '(none)';

type Filters = Partial<Record<Dimension, string>>;

function GroupTable({ dimension, rows, onPick }: Readonly<{ dimension: Dimension; rows: Group[]; onPick: (key: string) => void }>) {
  const columns: Array<DataColumn<Group>> = [
    { field: 'key', header: NAMES[dimension], hideable: false, value: (g) => originLabel(dimension, g.key) },
    { field: 'visitors', header: 'Visitors', type: 'number' },
    { field: 'sessions', header: 'Visits', type: 'number' },
    { field: 'share', header: 'Share', type: 'number', render: (g) => formatFigure(g.share, 'percent') },
    { field: 'bounceRate', header: 'Bounce rate', type: 'number', render: (g) => formatFigure(g.bounceRate, 'percent') },
    { field: 'avgTimeMs', header: 'Average visit', type: 'number', render: (g) => formatFigure(g.avgTimeMs, 'duration') },
    { field: 'goals', header: 'Goals', type: 'number' },
    { field: 'goalRate', header: 'Reached a goal', type: 'number', render: (g) => formatFigure(g.goalRate, 'percent') },
    { field: 'value', header: 'Goal value', type: 'number', render: (g) => formatFigure(g.value, 'currency') },
  ];
  return (
    <DataTable<Group>
      tableId={`traffic-${dimension}`}
      ariaLabel={`Visitors by ${NAMES[dimension].toLowerCase()}`}
      columns={columns}
      rows={rows}
      savedViews={false}
      getRowId={(g) => g.key || NOT_KNOWN}
      rowLabel={(g) => originLabel(dimension, g.key)}
      onRowClick={(g) => onPick(g.key || NOT_KNOWN)}
      emptyText="No visits in this period."
    />
  );
}

/** Visitors: where they come from and what with, and which of them reach a goal. */
export function Visitors({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const { period, setPeriod, query } = usePeriod();
  const [view, setView] = useState(0);
  const [dimension, setDimension] = useState<Dimension>('channel');
  const [credit, setCredit] = useState('last');
  const [filters, setFilters] = useState<Filters>({});
  const narrowed = Object.entries(filters) as Array<[Dimension, string]>;
  const extra = new URLSearchParams([['credit', credit], ...narrowed]).toString();
  const state = useApi<TrafficAnswer>(`${analyticsApi(org.slug, 'traffic')}?${query}&${extra}`);
  const choices = VIEWS[view]![1];
  const drop = (d: Dimension) => setFilters(Object.fromEntries(narrowed.filter(([key]) => key !== d)));
  const show = (next: number) => {
    setView(next);
    setDimension(VIEWS[next]![1][0]![0]);
  };
  return (
    <Stack spacing={2}>
      <SectionHeader
        title={title}
        description="Where people come from, what they use, and which visits reach a goal. A person counts once, however often they came."
        actions={<PeriodBar value={period} onChange={setPeriod} platforms compares />}
      />
      {narrowed.length > 0 && (
        <Stack direction="row" sx={{ flexWrap: 'wrap', gap: 1 }} aria-label="Only these visits" role="group">
          {narrowed.map(([d, value]) => <Chip key={d} label={`${NAMES[d]}: ${originLabel(d, value)}`} onDelete={() => drop(d)} />)}
        </Stack>
      )}
      <Loaded state={state}>
        {(d) => d.tiles.every((t) => !t.value && !t.previous) && narrowed.length === 0 ? (
          <Alert severity="info">
            No visits yet. Add the tracking tag to your website from <Link component={RouterLink} to={sectionPath(org.slug, 'tracking')}>Tracking setup</Link>.
          </Alert>
        ) : (
          <Stack spacing={2}>
            <Truncated truncated={d.truncated} />
            <TileGrid tiles={d.tiles} compare={d.window.compare} />
            <Box sx={halves}>
              <PageChart
                title="Visitors and visits"
                labels={d.series.buckets}
                series={[
                  { key: 'people', label: 'Visitors', data: d.series.people },
                  { key: 'visits', label: 'Visits', data: d.series.counts },
                ]}
              />
              <PageChart
                title="Visits by channel"
                type="doughnut"
                axis="category"
                labels={d.groups.channel.map((g) => originLabel('channel', g.key))}
                series={[{ key: 'visits', label: 'Visits', data: d.groups.channel.map((g) => g.sessions) }]}
              />
            </Box>
            <Card title="Compare groups">
              <Stack spacing={1.5}>
                <Tabs value={view} onChange={(_, next: number) => show(next)} variant="scrollable" aria-label="Group visits by">
                  {VIEWS.map(([name]) => <Tab key={name} label={name} />)}
                </Tabs>
                <Stack direction="row" sx={{ flexWrap: 'wrap', gap: 1, alignItems: 'center' }}>
                  {choices.length > 1 && (
                    <TextField select size="small" label="Group by" value={dimension} onChange={(e) => setDimension(e.target.value as Dimension)} sx={{ minWidth: 190 }}>
                      {choices.map(([key, label]) => <MenuItem key={key} value={key}>{label}</MenuItem>)}
                    </TextField>
                  )}
                  <TextField select size="small" label="Credit goals to" value={credit} onChange={(e) => setCredit(e.target.value)} sx={{ minWidth: 230 }}>
                    <MenuItem value="last">The visit they happened in</MenuItem>
                    <MenuItem value="first">The person’s first visit ever</MenuItem>
                  </TextField>
                  <Typography variant="caption" color="text.secondary">Goals:</Typography>
                  {d.goalEvents.map((name) => <StatusChip key={name} label={name} tone="neutral" />)}
                </Stack>
                <Typography variant="caption" color="text.secondary">Choose a row to see only its visits. Countries come from the visitor’s time zone; addresses are never kept.</Typography>
                {dimension === 'country' && d.groups.country.length > 0 && <WorldMap places={d.groups.country.map((g) => ({ key: g.key, label: originLabel('country', g.key), visitors: g.visitors }))} />}
                <GroupTable dimension={dimension} rows={d.groups[dimension]} onPick={(key) => setFilters({ ...filters, [dimension]: key })} />
              </Stack>
            </Card>
          </Stack>
        )}
      </Loaded>
    </Stack>
  );
}
