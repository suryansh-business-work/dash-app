import { Card, DataTable, SectionHeader, sectionPath, Stat, useApi, usePortal, type DataColumn } from '@dashapp/platform-ui';
import Autocomplete from '@mui/material/Autocomplete';
import Box from '@mui/material/Box';
import Link from '@mui/material/Link';
import MenuItem from '@mui/material/MenuItem';
import Stack from '@mui/material/Stack';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableHead from '@mui/material/TableHead';
import TableRow from '@mui/material/TableRow';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useDebounced } from '@dashapp/platform-ui';
import { useState } from 'react';
import { Link as RouterLink } from 'react-router-dom';
import { analyticsApi, type Heat, type HeatmapAnswer } from './api.ts';
import { daysOf, formatFigure } from './format.ts';
import { WithImage } from './PageChart.tsx';
import { PeriodBar, PLATFORMS, usePeriod } from './Period.tsx';
import { grid, halves, Loaded } from './Shared.tsx';

type By = '' | 'before' | 'platform' | 'version';
const BY: Array<[By, string]> = [['', 'Nothing'], ['before', 'The period before'], ['platform', 'A platform'], ['version', 'An app version']];

/** "Row 3, column 5" counts from the top left of the page. */
const placeOf = (c: { row: number; column: number }) => `Row ${c.row + 1}, column ${c.column + 1}`;
const pointsText = (points: number) => `${points > 0 ? '+' : '−'}${Math.abs(points).toLocaleString()}`;

/** What one part of the page says and how strong it is drawn, from 0 to 1; a negative strength is the other way. */
type Spot = { text: string; about: string; strength: number };

/**
 * The page from top to bottom, in parts. Each part that counts has its figure written in it, so colour only helps.
 * With a picture of the page behind it the parts take its shape, so a click lies where it was made.
 */
function PageGrid({ label, rows, columns, spots, picture }: Readonly<{ label: string; rows: number; columns: number; spots: Map<string, Spot>; picture?: string }>) {
  const [shape, setShape] = useState(0);
  const shaped = Boolean(picture) && shape > 0;
  return (
    <Box sx={{ position: 'relative', border: 1, borderColor: 'divider', borderRadius: 1, overflow: 'hidden', maxWidth: 560, ...(shaped && { aspectRatio: shape }) }}>
      {picture && (
        <Box
          component="img" src={picture} alt="" crossOrigin="anonymous" onLoad={(e) => setShape(e.currentTarget.naturalWidth / (e.currentTarget.naturalHeight || 1))}
          sx={{ position: 'absolute', inset: 0, width: '100%', height: '100%', objectFit: 'fill', opacity: 0.55 }}
        />
      )}
      <Box role="img" aria-label={label} sx={{ position: 'relative', display: 'grid', gridTemplateColumns: `repeat(${columns}, minmax(0, 1fr))`, ...(shaped && { height: '100%', gridTemplateRows: `repeat(${rows}, minmax(0, 1fr))` }) }}>
        {Array.from({ length: rows * columns }, (_, i) => {
          const spot = spots.get(`${Math.floor(i / columns)}|${i % columns}`);
          const strong = Math.abs(spot?.strength ?? 0);
          return (
            <Box
              key={i} title={spot?.about}
              sx={{ position: 'relative', height: shaped ? 'auto' : 24, display: 'grid', placeItems: 'center', outline: '1px solid', outlineColor: 'divider', fontSize: '0.75rem', fontVariantNumeric: 'tabular-nums' }}
            >
              {spot && <Box aria-hidden sx={{ position: 'absolute', inset: 0, opacity: 0.12 + strong * 0.38, bgcolor: spot.strength < 0 ? 'info.main' : 'primary.main' }} />}
              <Box component="span" sx={{ position: 'relative', color: 'text.primary' }}>{spot?.text}</Box>
            </Box>
          );
        })}
      </Box>
    </Box>
  );
}

type Place = { key: string; place: string; element: string; clicks: number; share: number };
const PLACES: Array<DataColumn<Place>> = [
  { field: 'place', header: 'Place', hideable: false },
  { field: 'element', header: 'Clicked most there', value: (p) => p.element || '—' },
  { field: 'clicks', header: 'Clicks', type: 'number' },
  { field: 'share', header: 'Of all clicks', type: 'number', render: (p) => formatFigure(p.share, 'percent') },
];

function Clicks({ title, about, heat, rows, columns, tableId, picture }: Readonly<{ title: string; about: string; heat: Heat; rows: number; columns: number; tableId: string; picture?: string }>) {
  const most = heat.cells[0]?.clicks ?? 1;
  const spots = new Map(heat.cells.map((c) => [`${c.row}|${c.column}`, { text: c.clicks.toLocaleString(), about: `${placeOf(c)}: ${c.clicks} clicks (${c.share}%)`, strength: c.clicks / most }]));
  const places = heat.cells.map((c) => ({ key: `${c.row}|${c.column}`, place: placeOf(c), element: c.element, clicks: c.clicks, share: c.share }));
  const top = heat.cells[0];
  return (
    <Card title={title}>
      {top ? (
        <Stack spacing={1.5}>
          <Typography variant="body2">{`${heat.clicks.toLocaleString()} clicks. Most are in ${placeOf(top).toLowerCase()}${top.element && `, on “${top.element}”`}: ${top.share}%.`}</Typography>
          <WithImage name={title} about={about}><PageGrid label={`${title}: where the page is clicked, from top to bottom. The table below has every figure.`} rows={rows} columns={columns} spots={spots} picture={picture} /></WithImage>
          <DataTable<Place> tableId={tableId} ariaLabel={`${title} by place`} columns={PLACES} rows={places} getRowId={(p) => p.key} savedViews={false} searchPlaceholder="Find an element" />
        </Stack>
      ) : <Typography variant="body2" color="text.secondary">No clicks with a place here. The tracking script sends where a click was; apps send click_x and click_y, 0 to 100.</Typography>}
    </Card>
  );
}

/** How far down visits got, as bars with their figures; the other side's beside them. */
function Depth({ about, heat, compared, beside }: Readonly<{ about: string; heat: Heat; compared: Heat | null; beside: string }>) {
  const other = new Map(compared?.reach.map((r) => [r.depth, r]));
  const bar = (share: number, color: string) => <Box aria-hidden sx={{ height: 8, borderRadius: 1, width: `${share}%`, minWidth: 2, bgcolor: color }} />;
  return (
    <Card title="How far people scroll">
      {heat.visits === 0 ? <Typography variant="body2" color="text.secondary">Nothing is known about scrolling here. The tracking script sends it; apps send scroll_depth, 0 to 100, when a screen is left.</Typography> : (
        <WithImage name="How far people scroll" about={about}><Table size="small" aria-label="How far people scroll">
          <TableHead>
            <TableRow><TableCell>Saw at least</TableCell><TableCell aria-hidden sx={{ width: '40%' }} /><TableCell align="right">Visits</TableCell>{compared && <TableCell align="right">{beside}</TableCell>}</TableRow>
          </TableHead>
          <TableBody>
            {heat.reach.map((r) => {
              const before = other.get(r.depth);
              return (
                <TableRow key={r.depth}>
                  <TableCell sx={{ whiteSpace: 'nowrap' }}>{`${r.depth}% of the page`}</TableCell>
                  <TableCell aria-hidden><Stack spacing={0.5}>{bar(r.share, 'primary.main')}{before && bar(before.share, 'text.disabled')}</Stack></TableCell>
                  <TableCell align="right">{`${formatFigure(r.share, 'percent')} (${r.visits.toLocaleString()})`}</TableCell>
                  {compared && <TableCell align="right">{before ? `${formatFigure(before.share, 'percent')} (${before.visits.toLocaleString()})` : '—'}</TableCell>}
                </TableRow>
              );
            })}
          </TableBody>
        </Table></WithImage>
      )}
    </Card>
  );
}

type Moved = { key: string; place: string; points: number };
const MOVED: Array<DataColumn<Moved>> = [
  { field: 'place', header: 'Place', hideable: false },
  { field: 'points', header: 'Difference in points', type: 'number', render: (m) => pointsText(m.points) },
];

/** Where the clicks' shares differ: + is clicked more on this side. */
function Difference({ about, moved, rows, columns, beside, picture }: Readonly<{ about: string; moved: NonNullable<HeatmapAnswer['difference']>; rows: number; columns: number; beside: string; picture?: string }>) {
  const most = Math.abs(moved[0]?.points ?? 1);
  const spots = new Map(moved.map((m) => [`${m.row}|${m.column}`, { text: pointsText(m.points), about: `${placeOf(m)}: ${pointsText(m.points)} points`, strength: m.points / most }]));
  return (
    <Card title="Difference">
      {moved.length === 0 ? <Typography variant="body2" color="text.secondary">Both sides are clicked in the same places.</Typography> : (
        <Stack spacing={1.5}>
          <Typography variant="body2">{`Each place’s share of the clicks, less its share under “${beside}”, in percentage points. + is clicked more here, − less.`}</Typography>
          <WithImage name="Difference by place" about={about}><PageGrid label="Difference by place. The table below has every figure." rows={rows} columns={columns} spots={spots} picture={picture} /></WithImage>
          <DataTable<Moved> tableId="analytics-heatmap-difference" ariaLabel="Difference by place" columns={MOVED} rows={moved.map((m) => ({ key: `${m.row}|${m.column}`, place: placeOf(m), points: m.points }))} getRowId={(m) => m.key} savedViews={false} />
        </Stack>
      )}
    </Card>
  );
}

/** Heatmaps: where a screen is clicked and how far it is read, also beside the period before, a platform or a version. */
export function Heatmaps({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const { period, setPeriod, query } = usePeriod();
  const [screen, setScreen] = useState('');
  const [by, setBy] = useState<By>('');
  const [platform, setPlatform] = useState('mweb');
  const [version, setVersion] = useState('');
  const typed = useDebounced(version.trim(), 400);
  const against = { '': '', before: '', platform, version: typed }[by];
  const asks = by === 'version' && !typed ? '' : by;
  const q = new URLSearchParams({ screen, by: asks, against });
  const state = useApi<HeatmapAnswer>(`${analyticsApi(org.slug, 'heatmap')}?${query}&${q.toString()}`);
  const beside = { '': '', before: 'The period before', platform: PLATFORMS.find(([key]) => key === platform)![1], version: `Version ${typed}` }[asks];
  const about = (d: HeatmapAnswer, side = '') => [d.screen, daysOf(d.window), side].filter(Boolean).join(' · ');
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="Where a page or screen is clicked and how far people scroll. The page is cut into 10 columns and 20 rows, from its top left." actions={<PeriodBar value={period} onChange={setPeriod} platforms compares={by === 'before'} />} />
      <Stack direction="row" sx={{ flexWrap: 'wrap', gap: 1.5 }}>
        <Autocomplete
          freeSolo disableClearable options={state.data?.screens ?? []} value={screen || (state.data?.screen ?? '')} onChange={(_, next) => setScreen(next.trim())} sx={{ flex: '1 1 260px', maxWidth: 420 }}
          renderInput={(params) => <TextField {...params} size="small" label="Page or screen" />}
        />
        <TextField select size="small" label="Compare with" value={by} onChange={(e) => setBy(e.target.value as By)} sx={{ minWidth: 190 }} slotProps={{ inputLabel: { shrink: true }, select: { displayEmpty: true } }}>
          {BY.map(([key, label]) => <MenuItem key={key} value={key}>{label}</MenuItem>)}
        </TextField>
        {by === 'platform' && (
          <TextField select size="small" label="Other platform" value={platform} onChange={(e) => setPlatform(e.target.value)} sx={{ minWidth: 150 }}>
            {PLATFORMS.slice(1).map(([key, label]) => <MenuItem key={key} value={key}>{label}</MenuItem>)}
          </TextField>
        )}
        {by === 'version' && <TextField size="small" label="Other app version" placeholder="Like 2.1.0" value={version} onChange={(e) => setVersion(e.target.value)} />}
      </Stack>
      <Loaded state={state}>
        {(d) => d.screen ? (
          <Stack spacing={2}>
            <Box sx={grid}>
              <Stat label="Clicks" value={d.heat.clicks.toLocaleString()} hint={d.compared ? `${beside}: ${d.compared.clicks.toLocaleString()}` : undefined} />
              <Stat label="Average scroll" value={formatFigure(d.heat.averageDepth, 'percent')} hint={d.compared ? `${beside}: ${formatFigure(d.compared.averageDepth, 'percent')}` : 'Of the page, seen by a visit'} />
            </Box>
            <Typography variant="body2" color="text.secondary">
              {d.picture ? 'Behind the heatmap: the picture kept for this page. ' : 'The heatmap has no picture of the page behind it. '}
              <Link component={RouterLink} to={sectionPath(org.slug, 'screen-pictures')}>{d.picture ? 'Change the pictures' : 'Add a picture of this page'}</Link>
            </Typography>
            <Box sx={halves}>
              <Clicks title={d.compared ? 'This period and filter' : 'Clicks'} about={about(d)} heat={d.heat} rows={d.rows} columns={d.columns} tableId="analytics-heatmap" picture={d.picture?.url} />
              {d.compared ? <Clicks title={beside} about={about(d, `beside it: ${beside}`)} heat={d.compared} rows={d.rows} columns={d.columns} tableId="analytics-heatmap-beside" picture={d.picture?.url} /> : <Depth about={about(d)} heat={d.heat} compared={null} beside="" />}
            </Box>
            {d.compared && (
              <Box sx={halves}>
                <Difference about={about(d, beside)} moved={d.difference!} rows={d.rows} columns={d.columns} beside={beside} picture={d.picture?.url} />
                <Depth about={about(d, beside)} heat={d.heat} compared={d.compared} beside={beside} />
              </Box>
            )}
          </Stack>
        ) : <Card><Typography variant="body2" color="text.secondary">No page was opened in this period. Put the tracking script on your website, under Tracking setup.</Typography></Card>}
      </Loaded>
    </Stack>
  );
}
