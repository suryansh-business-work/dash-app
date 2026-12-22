import { Card, DataTable, SectionHeader, sectionPath, Stat, StatusChip, useApi, usePortal, type DataColumn } from '@dashapp/platform-ui';
import Autocomplete from '@mui/material/Autocomplete';
import Box from '@mui/material/Box';
import Link from '@mui/material/Link';
import MenuItem from '@mui/material/MenuItem';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { Link as RouterLink } from 'react-router-dom';
import { analyticsApi, type ComponentsAnswer, type ScreenPart } from './api.ts';
import { daysOf, formatFigure } from './format.ts';
import { WithImage } from './PageChart.tsx';
import { PeriodBar, usePeriod } from './Period.tsx';
import { grid, Loaded } from './Shared.tsx';

type Metric = 'time' | 'clicks' | 'ignored';
const METRICS: Array<[Metric, string]> = [['time', 'Time in view'], ['clicks', 'Clicks per view'], ['ignored', 'Seen but not used']];
const seconds = (ms: number | null) => (ms === null ? '—' : `${(ms / 1000).toFixed(1)} s`);

/** How strong a part is drawn, from 0 to 1, against the strongest on the screen. */
function strengths(parts: ScreenPart[], metric: Metric): Map<string, number> {
  const of = (p: ScreenPart) => ({ time: p.averageExposureMs ?? 0, clicks: p.clickRate ?? 0, ignored: p.ignored ? 1 : 0 })[metric];
  const top = Math.max(0, ...parts.map(of));
  return new Map(parts.map((p) => [p.name, top > 0 ? of(p) / top : 0]));
}

/**
 * The parts that lie somewhere, over the picture of the page when there is one, else in the shape of the page. Each part
 * has its figures in its title and in the table, so colour only helps.
 */
function PartsOnPage({ d, metric }: Readonly<{ d: ComponentsAnswer; metric: Metric }>) {
  const [shape, setShape] = useState(0);
  const placed = d.parts.filter((p) => p.box);
  const strong = strengths(placed, metric);
  const ratio = d.picture && shape > 0 ? 1 / shape : (d.pageRatio ?? 2);
  return (
    <Box sx={{ position: 'relative', width: '100%', maxWidth: 360, height: 0, pb: `${Math.min(ratio, 6) * 100}%`, border: 1, borderColor: 'divider', borderRadius: 1, overflow: 'hidden' }}>
      {d.picture && (
        <Box
          component="img" src={d.picture.url} alt="" crossOrigin="anonymous" onLoad={(e) => setShape(e.currentTarget.naturalWidth / (e.currentTarget.naturalHeight || 1))}
          sx={{ position: 'absolute', inset: 0, width: '100%', height: '100%', objectFit: 'fill', opacity: 0.55 }}
        />
      )}
      <Box role="img" aria-label={`${d.screen}: where its named parts lie, from the top to the bottom. The table has every figure.`} sx={{ position: 'absolute', inset: 0 }}>
        {placed.map((p) => (
          <Box
            key={p.name} title={`${p.name}: ${p.views} views, ${p.clicks} clicks, ${seconds(p.averageExposureMs)} in view`}
            sx={{ position: 'absolute', left: `${p.box!.x}%`, top: `${p.box!.y}%`, width: `${p.box!.w}%`, height: `${p.box!.h}%`, border: 1, borderColor: 'divider', bgcolor: 'primary.main', opacity: 0.15 + strong.get(p.name)! * 0.55, overflow: 'hidden', fontSize: '0.7rem', color: 'text.primary' }}
          >
            <Box component="span" sx={{ position: 'relative' }}>{p.name}</Box>
          </Box>
        ))}
      </Box>
    </Box>
  );
}

const COLUMNS: Array<DataColumn<ScreenPart>> = [
  { field: 'name', header: 'Part', hideable: false },
  { field: 'views', header: 'Seen by', type: 'number', render: (p) => p.views.toLocaleString() },
  { field: 'seenShare', header: 'Of page views', type: 'number', render: (p) => formatFigure(p.seenShare, 'percent') },
  { field: 'clicks', header: 'Clicks', type: 'number' },
  { field: 'clickRate', header: 'Clicks per view', type: 'number', render: (p) => formatFigure(p.clickRate, 'percent') },
  { field: 'averageExposureMs', header: 'Time in view', type: 'number', render: (p) => seconds(p.averageExposureMs) },
  { field: 'ignored', header: 'Used?', render: (p) => (p.ignored ? <StatusChip label="Seen but not used" tone="warn" /> : <>—</>) },
];

/** Which named parts of a screen are seen, for how long, and used. */
export function ComponentHeatmap({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const { period, setPeriod, query } = usePeriod();
  const [screen, setScreen] = useState('');
  const [metric, setMetric] = useState<Metric>('time');
  const state = useApi<ComponentsAnswer>(`${analyticsApi(org.slug, 'components')}?${query}&${new URLSearchParams({ screen })}`);
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="Which parts of a page people see, for how long, and whether they use them. Name a part on your website with data-track=“buy-button”. A part is seen when at least half of it is in view for half a second. It shows time on screen, never where eyes were." actions={<PeriodBar value={period} onChange={setPeriod} platforms />} />
      <Stack direction="row" sx={{ flexWrap: 'wrap', gap: 1.5 }}>
        <Autocomplete
          freeSolo disableClearable options={state.data?.screens ?? []} value={screen || (state.data?.screen ?? '')} onChange={(_, next) => setScreen(next.trim())} sx={{ flex: '1 1 260px', maxWidth: 420 }}
          renderInput={(params) => <TextField {...params} size="small" label="Page or screen" />}
        />
        <TextField select size="small" label="Shade by" value={metric} onChange={(e) => setMetric(e.target.value as Metric)} sx={{ minWidth: 190 }}>
          {METRICS.map(([key, label]) => <MenuItem key={key} value={key}>{label}</MenuItem>)}
        </TextField>
      </Stack>
      <Loaded state={state}>
        {(d) => d.parts.length === 0 ? (
          <Card><Typography variant="body2" color="text.secondary">{d.screen ? 'No named part of this page was seen in this period.' : 'No named part was seen in this period.'} Put data-track=“name” on the elements that matter; the tracking script does the rest.</Typography></Card>
        ) : (
          <Stack spacing={2}>
            <Box sx={grid}>
              <Stat label="Parts seen" value={d.parts.length.toLocaleString()} hint={`${d.pageViews.toLocaleString()} page views`} />
              <Stat label="Seen but not used" value={d.parts.filter((p) => p.ignored).length.toLocaleString()} hint={`Seen by at least ${d.minViews} visits, never clicked`} />
            </Box>
            <Typography variant="body2" color="text.secondary">
              {d.picture ? 'Behind the parts: the picture kept for this page. ' : 'No picture of this page is kept. '}
              <Link component={RouterLink} to={sectionPath(org.slug, 'screen-pictures')}>{d.picture ? 'Change the pictures' : 'Add a picture of this page'}</Link>
            </Typography>
            <Card title={d.screen}>
              <Stack spacing={1.5}>
                {d.parts.some((p) => p.box) && <WithImage name={`${d.screen} parts`} about={`${d.screen} · ${daysOf(d.window)}`}><PartsOnPage d={d} metric={metric} /></WithImage>}
                <DataTable<ScreenPart> tableId="analytics-components" ariaLabel={`Named parts of ${d.screen}`} columns={COLUMNS} rows={d.parts} getRowId={(p) => p.name} savedViews={false} searchPlaceholder="Find a part" />
              </Stack>
            </Card>
          </Stack>
        )}
      </Loaded>
    </Stack>
  );
}
