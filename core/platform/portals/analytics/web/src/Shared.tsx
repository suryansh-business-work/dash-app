import { Card, formatValue, ModuleSection, ScrollBox, TrendChart, usePortal, type Module } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Paper from '@mui/material/Paper';
import Skeleton from '@mui/material/Skeleton';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableHead from '@mui/material/TableHead';
import TableRow from '@mui/material/TableRow';
import TableSortLabel from '@mui/material/TableSortLabel';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useState, type ReactNode } from 'react';
import type { Board, Breakdown, Compare, Count, FigureFormat, Table as RankedRows, Tile, Trend } from './api.ts';
import { changeLine, formatFigure } from './format.ts';
import { WithImage } from './PageChart.tsx';
import { TargetButton, TargetLine } from './Targets.tsx';

/** What `useApi` answers. */
export type ApiState<T> = { data: T | null; error: Error | null; loading: boolean; reload: () => void };

/** A page's data: a skeleton while it first loads, the error with a retry, then the page. */
export function Loaded<T>({ state, children }: Readonly<{ state: ApiState<T>; children: (data: T) => ReactNode }>) {
  if (state.error && !state.data) {
    return (
      <Alert severity="error" action={<Button color="inherit" size="small" onClick={state.reload}>Retry</Button>}>
        {state.error.message}
      </Alert>
    );
  }
  if (!state.data) return <Skeleton variant="rounded" height={160} aria-label="Loading" />;
  return <>{children(state.data)}</>;
}

/** Said when a busy period was read only up to the cap. */
export function Truncated({ truncated }: Readonly<{ truncated: boolean }>) {
  return truncated ? <Alert severity="info">This period has more events than one read takes, so the figures cover its first 200,000. Choose a shorter period for exact numbers.</Alert> : null;
}

export const grid = { display: 'grid', gap: 1.5, gridTemplateColumns: { xs: 'minmax(0, 1fr)', sm: 'repeat(2, minmax(0, 1fr))', lg: 'repeat(4, minmax(0, 1fr))' } } as const;
export const halves = { display: 'grid', gap: 1.5, gridTemplateColumns: { xs: 'minmax(0, 1fr)', lg: 'repeat(2, minmax(0, 1fr))' } } as const;

/**
 * What a tile says: its figure, how it moved against the compared period, and its target. `onTarget` lets owners and
 * admins set one; it runs after a change, for the page to load again.
 */
export function TileBody({ tile, compare, onTarget }: Readonly<{ tile: Tile; compare?: Compare; onTarget?: () => void }>) {
  const change = changeLine(tile, compare);
  const color = { good: 'success.main', bad: 'error.main', neutral: 'text.secondary' }[change.tone];
  return (
    <>
      <Typography sx={{ fontSize: '1.375rem', fontWeight: 650, lineHeight: 1.3 }}>{formatFigure(tile.value, tile.format)}</Typography>
      <Typography variant="caption" component="p" sx={{ color }}>{change.text}</Typography>
      <TargetLine tile={tile} />
      {tile.hint && <Typography variant="caption" component="p" color="text.secondary">{tile.hint}</Typography>}
      {onTarget && <TargetButton tile={tile} onSaved={onTarget} />}
    </>
  );
}

type TileOptions = { compare?: Compare; onTarget?: () => void; action?: (tile: Tile) => ReactNode };

export function TileCard({ tile, action, ...rest }: Readonly<{ tile: Tile } & TileOptions>) {
  return (
    <Paper variant="outlined" sx={{ p: 1.5, minWidth: 0 }} aria-label={tile.label}>
      <Typography variant="caption" color="text.secondary">{tile.label}</Typography>
      <TileBody tile={tile} {...rest} />
      {action?.(tile)}
    </Paper>
  );
}

export function TileGrid({ tiles, ...rest }: Readonly<{ tiles: Tile[] } & TileOptions>) {
  return <Box sx={grid}>{tiles.map((t) => <TileCard key={t.key} tile={t} {...rest} />)}</Box>;
}

/** Chart values: percentages become fractions, durations minutes, as the shared chart expects. */
export function chartData(values: number[], format: FigureFormat): { data: number[]; format: 'number' | 'currency' | 'percent' } {
  if (format === 'percent') return { data: values.map((v) => v / 100), format: 'percent' };
  if (format === 'duration') return { data: values.map((v) => Math.round(v / 6000) / 10), format: 'number' };
  return { data: values, format: format === 'currency' ? 'currency' : 'number' };
}

export function TrendCard({ trend, description = '' }: Readonly<{ trend: Trend; description?: string }>) {
  const series = trend.series.map((s) => ({ key: s.key, label: s.label, data: chartData(s.values, trend.format).data }));
  const format = chartData([], trend.format).format;
  const unit = trend.format === 'duration' ? ' (minutes)' : '';
  return <TrendChart title={`${trend.title}${unit}`} description={description} labels={trend.buckets} series={series} format={format} />;
}

/** The parts of a whole, such as payments by method. */
export function BreakdownChart({ breakdown: b }: Readonly<{ breakdown: Breakdown }>) {
  const { data, format } = chartData(b.slices.map((s) => s.value), b.format);
  return <TrendChart title={b.title} type="doughnut" axis="category" labels={b.slices.map((s) => s.label)} series={[{ key: b.key, label: b.title, data }]} format={format} />;
}

/** A longer list than this gets a search box. */
const SEARCH_FROM = 8;

/** A ranked table as the server sent it: search by name, and sort by any of its figures. */
export function RankedTable({ table }: Readonly<{ table: RankedRows }>) {
  const [find, setFind] = useState('');
  const [sort, setSort] = useState<{ by: number; up: boolean } | null>(null);
  const wanted = find.trim().toLowerCase();
  const rows = table.rows.filter(([name]) => name.toLowerCase().includes(wanted));
  if (sort) {
    const of = (row: RankedRows['rows'][number]) => row[1][sort.by] ?? Number.NEGATIVE_INFINITY;
    rows.sort((a, b) => (sort.up ? of(a) - of(b) : of(b) - of(a)));
  }
  return (
    <>
      {table.rows.length > SEARCH_FROM && <TextField size="small" type="search" label="Find by name" value={find} onChange={(e) => setFind(e.target.value)} sx={{ my: 1, maxWidth: 280 }} />}
      <ScrollBox label={table.title}>
        <Table size="small" aria-label={table.title}>
          <TableHead>
            <TableRow>
              <TableCell>Name</TableCell>
              {table.columns.map(([name], i) => {
                const on = sort?.by === i;
                const direction = on && sort.up ? 'asc' : 'desc';
                return (
                  <TableCell key={name} align="right" sortDirection={on ? direction : false}>
                    <TableSortLabel active={on} direction={direction} onClick={() => setSort({ by: i, up: on && !sort.up })}>{name}</TableSortLabel>
                  </TableCell>
                );
              })}
            </TableRow>
          </TableHead>
          <TableBody>
            {rows.map(([name, values]) => (
              <TableRow key={name}>
                <TableCell>{name}</TableCell>
                {table.columns.map(([column, format], i) => <TableCell key={column} align="right" sx={{ fontVariantNumeric: 'tabular-nums' }}>{formatFigure(values[i], format)}</TableCell>)}
              </TableRow>
            ))}
            {rows.length === 0 && <TableRow><TableCell colSpan={table.columns.length + 1}>Nothing by that name.</TableCell></TableRow>}
          </TableBody>
        </Table>
      </ScrollBox>
    </>
  );
}

/** A ranked list of counts. */
export function CountList({ title, counts, empty = 'Nothing yet.', label = (k: string) => k }: Readonly<{ title: string; counts: Count[]; empty?: string; label?: (key: string) => string }>) {
  return (
    <Card title={title}>
      {counts.length === 0 ? (
        <Typography variant="body2" color="text.secondary">{empty}</Typography>
      ) : (
        <ScrollBox label={title}>
          <Table size="small" aria-label={title}>
            <TableBody>
              {counts.map((c) => (
                <TableRow key={c.key}>
                  <TableCell sx={{ overflowWrap: 'anywhere' }}>{label(c.key) || '—'}</TableCell>
                  <TableCell align="right" sx={{ fontVariantNumeric: 'tabular-nums' }}>{formatValue(c.count, 'number')}</TableCell>
                </TableRow>
              ))}
            </TableBody>
          </Table>
        </ScrollBox>
      )}
    </Card>
  );
}

/** A dashboard from the server: tiles, trends, breakdowns and a ranked table. */
export function BoardView({ board, compare }: Readonly<{ board: Board; compare?: Compare }>) {
  return (
    <>
      <TileGrid tiles={board.tiles} compare={compare} />
      <Box sx={halves}>
        {board.trends.map((t) => <WithImage key={t.key} name={t.title}><TrendCard trend={t} /></WithImage>)}
        {board.breakdowns.map((b) => <WithImage key={b.key} name={b.title}><BreakdownChart breakdown={b} /></WithImage>)}
      </Box>
      {board.table && board.table.rows.length > 0 && <Card title={board.table.title}><RankedTable table={board.table} /></Card>}
    </>
  );
}

/** A module of this portal's definition. */
export function useModule(id: string): Module | undefined {
  return usePortal().definition.modules.find((m) => m.id === id);
}

/** The records of a module, under a page's dashboard. */
export function Records({ id, title }: Readonly<{ id: string; title: string }>) {
  const module = useModule(id);
  return module ? <ModuleSection module={module} title={title} /> : null;
}
