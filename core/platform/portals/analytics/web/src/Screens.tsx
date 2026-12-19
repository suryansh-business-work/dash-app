import { Card, DataTable, SectionHeader, StatusChip, usePortal, useApi, type DataColumn } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { analyticsApi, type ElementRow, type ElementsAnswer, type ScreenRow, type ScreensAnswer } from './api.ts';
import { ExportButton } from './Exports.tsx';
import { formatDuration, formatFigure, personLabel } from './format.ts';
import { PageChart } from './PageChart.tsx';
import { PeriodBar, usePeriod } from './Period.tsx';
import { CountList, halves, Loaded, Truncated } from './Shared.tsx';

/** How well a screen works, 0 to 100, in words too. */
export function Score({ value }: Readonly<{ value: number | null }>) {
  if (value === null) return <>—</>;
  if (value >= 80) return <StatusChip label={`${Math.round(value)} Good`} tone="good" />;
  if (value >= 50) return <StatusChip label={`${Math.round(value)} Fair`} tone="warn" />;
  return <StatusChip label={`${Math.round(value)} Poor`} tone="bad" />;
}

const SCREENS: Array<DataColumn<ScreenRow>> = [
  { field: 'screenName', header: 'Screen', hideable: false },
  { field: 'score', header: 'Experience', type: 'number', render: (s) => <Score value={s.score} /> },
  { field: 'views', header: 'Views', type: 'number' },
  { field: 'uniqueUsers', header: 'People', type: 'number' },
  { field: 'avgTimeMs', header: 'Average time', type: 'number', filterable: false, render: (s) => formatDuration(s.avgTimeMs) },
  { field: 'totalTimeMs', header: 'Total time', type: 'number', filterable: false, render: (s) => formatDuration(s.totalTimeMs) },
  { field: 'entries', header: 'Visits began here', type: 'number' },
  { field: 'exits', header: 'Visits ended here', type: 'number' },
  { field: 'exitRate', header: 'Exit rate', type: 'number', render: (s) => formatFigure(s.exitRate, 'percent') },
  { field: 'bounceRate', header: 'Bounce rate', type: 'number', render: (s) => formatFigure(s.bounceRate, 'percent') },
];

const ELEMENTS: Array<DataColumn<ElementRow>> = [
  { field: 'elementName', header: 'Element', hideable: false, value: (e) => [e.elementName || e.elementId, e.elementType].filter(Boolean).join(' · ') },
  { field: 'screenName', header: 'Screen', value: (e) => e.screenName || '—' },
  { field: 'clicks', header: 'Clicks', type: 'number' },
  { field: 'uniqueUsers', header: 'People', type: 'number' },
  { field: 'repeatClicks', header: 'Repeat clicks', type: 'number' },
  { field: 'ctr', header: 'CTR', type: 'number', render: (e) => formatFigure(e.ctr, 'percent') },
];
const idOf = (e: ElementRow) => `${e.screenName}|${e.key}`;

/** Screens: how often each is opened, how long people stay, and where they leave. */
export function Screens({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const { period, setPeriod, query } = usePeriod();
  const [selected, setSelected] = useState('');
  const name = selected ? `&name=${encodeURIComponent(selected)}` : '';
  const state = useApi<ScreensAnswer>(`${analyticsApi(org.slug, 'screens')}?${query}${name}`);
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="Screens and pages. Experience, from 0 to 100, falls with bounces, exits, errors and frustration; it needs 20 views." actions={<><PeriodBar value={period} onChange={setPeriod} platforms /><ExportButton what="screens" query={query} /></>} />
      <Loaded state={state}>
        {(d) => (
          <Stack spacing={2}>
            <Truncated truncated={d.truncated} />
            <Card title="Screens">
              {d.screens.length === 0 ? (
                <Typography variant="body2" color="text.secondary">No screen views in this period. Send a screen_view event with a screenName when a screen opens.</Typography>
              ) : (
                <DataTable<ScreenRow>
                  tableId="analytics-screens"
                  ariaLabel="Screens"
                  columns={SCREENS}
                  rows={d.screens}
                  getRowId={(r) => r.screenName}
                  onRowClick={(r) => setSelected(r.screenName)}
                  defaultSort={{ field: 'views', dir: 'desc' }}
                  searchPlaceholder="Find a screen"
                  savedViews={false}
                  exportFormats={[]}
                />
              )}
            </Card>
            {d.detail && (
              <>
                <PageChart
                  title={d.detail.screenName}
                  description={`${d.detail.views.toLocaleString()} views, ${formatDuration(d.detail.avgTimeMs)} on average`}
                  labels={d.detail.series.buckets}
                  series={[{ key: 'views', label: 'Views', data: d.detail.series.counts }, { key: 'people', label: 'People', data: d.detail.series.people }]}
                />
                <Box sx={halves}>
                  <CountList title="Came from" counts={d.detail.previousScreens} empty="Nobody came from another screen." />
                  <CountList title="Went to" counts={d.detail.nextScreens} empty="Nobody went on to another screen." />
                  <CountList title="Clicked here" counts={d.detail.elements} empty="No clicks on this screen." />
                  <CountList title="Platforms" counts={d.detail.platforms} />
                </Box>
              </>
            )}
          </Stack>
        )}
      </Loaded>
    </Stack>
  );
}

/** Clickstream: what people click, and how often a screen's visitors click each element. */
export function Clickstream({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const { period, setPeriod, query } = usePeriod();
  const [selected, setSelected] = useState<ElementRow | null>(null);
  const one = selected ? `&${new URLSearchParams({ element: selected.key, screen: selected.screenName }).toString()}` : '';
  const state = useApi<ElementsAnswer>(`${analyticsApi(org.slug, 'elements')}?${query}${one}`);
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="Buttons and links people click. CTR is clicks per view of the screen the element is on. Open an element for its trend and who clicks it." actions={<><PeriodBar value={period} onChange={setPeriod} platforms /><ExportButton what="clicks" query={query} /></>} />
      <Loaded state={state}>
        {(d) => (
          <Stack spacing={2}>
            <Truncated truncated={d.truncated} />
            <PageChart title="Clicks" labels={d.series.buckets} series={[{ key: 'clicks', label: 'Clicks', data: d.series.counts }, { key: 'people', label: 'People', data: d.series.people }]} />
            <Card title="Elements">
              {d.elements.length === 0 ? (
                <Typography variant="body2" color="text.secondary">No clicks in this period. Send an element_click event with an elementId or elementName.</Typography>
              ) : (
                <DataTable<ElementRow>
                  tableId="analytics-elements"
                  ariaLabel="Elements"
                  columns={ELEMENTS}
                  rows={d.elements}
                  getRowId={idOf}
                  rowLabel={(r) => r.elementName || r.elementId}
                  onRowClick={setSelected}
                  defaultSort={{ field: 'clicks', dir: 'desc' }}
                  searchPlaceholder="Find an element"
                  savedViews={false}
                  exportFormats={[]}
                />
              )}
            </Card>
            {d.detail && selected && (
              <>
                <PageChart
                  title={`Clicks on ${selected.elementName || selected.elementId}`}
                  description={`${d.detail.clicks.toLocaleString()} clicks by ${d.detail.uniqueUsers.toLocaleString()} people on ${selected.screenName || 'a screen with no name'}`}
                  labels={d.detail.series.buckets}
                  series={[{ key: 'clicks', label: 'Clicks', data: d.detail.series.counts }, { key: 'people', label: 'People', data: d.detail.series.people }]}
                />
                <Box sx={halves}>
                  <CountList title="Who clicked most" counts={d.detail.people} label={personLabel} />
                  <CountList title="Clicked on these screens" counts={d.detail.screens} />
                  <CountList title="Platforms" counts={d.detail.platforms} />
                  <CountList title="App versions" counts={d.detail.versions} empty="No versions sent yet." />
                </Box>
              </>
            )}
          </Stack>
        )}
      </Loaded>
    </Stack>
  );
}
