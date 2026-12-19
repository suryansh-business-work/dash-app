import { SectionHeader, sectionPath, usePortal, useApi } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import { Link as RouterLink } from 'react-router-dom';
import { analyticsApi, type ProductAnswer, type Tile } from './api.ts';
import { ExportButton } from './Exports.tsx';
import { TileBehind } from './Behind.tsx';
import { originLabel } from './format.ts';
import { PeriodNotes } from './Notes.tsx';
import { PageChart } from './PageChart.tsx';
import { PeriodBar, usePeriod } from './Period.tsx';
import { CountList, halves, Loaded, TileGrid, Truncated } from './Shared.tsx';

const PLATFORM_NAMES: Record<string, string> = { web: 'Web', mweb: 'Mobile web', ios: 'iOS', android: 'Android', desktop: 'Desktop', server: 'Server' };

/** Product overview: who used the apps, how much, and what they did most. */
export function ProductOverview({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const { period, setPeriod, query } = usePeriod();
  const state = useApi<ProductAnswer>(`${analyticsApi(org.slug, 'product')}?${query}`);
  // What is behind a figure is told for every platform together.
  const behind = period.platform === 'all' ? (tile: Tile) => <TileBehind tile={tile} query={query} /> : undefined;
  return (
    <Stack spacing={2}>
      <SectionHeader
        title={title}
        description="Your own apps and websites, from the events they send."
        actions={(
          <>
            <PeriodBar value={period} onChange={setPeriod} platforms compares />
            <ExportButton what="product" query={query} />
          </>
        )}
      />
      <Loaded state={state}>
        {(d) => d.overview.now.events === 0 && d.overview.before.events === 0 ? (
          <Alert severity="info">
            No events yet. Add a source and an ingestion key in{' '}
            <Link component={RouterLink} to={sectionPath(org.slug, 'tracking')}>Tracking setup</Link>, then send events from your app or website.
          </Alert>
        ) : (
          <Stack spacing={2}>
            <Truncated truncated={d.truncated} />
            <TileGrid tiles={d.tiles} compare={d.window.compare} onTarget={state.reload} action={behind} />
            <SectionHeader level={2} title="Habits" description="How often people come back: by day, week and month, and one, seven and thirty days after their first visit." />
            <TileGrid tiles={d.habits} compare={d.window.compare} onTarget={state.reload} action={behind} />
            <Box sx={halves}>
              <PageChart
                title="Active users"
                description={`${d.newUsers} new, ${d.returningUsers} seen before this period`}
                labels={d.overview.series.buckets}
                series={[{ key: 'people', label: 'Active users', data: d.overview.series.people }]}
              />
              <PageChart
                title="Events and sessions"
                labels={d.overview.series.buckets}
                series={[
                  { key: 'events', label: 'Events', data: d.overview.series.counts },
                  { key: 'sessions', label: 'Sessions', data: d.overview.sessionsSeries },
                ]}
              />
            </Box>
            <PeriodNotes query={query} />
            <Box sx={halves}>
              <CountList title="Top events" counts={d.overview.topEvents} />
              <CountList title="Top screens" counts={d.overview.topScreens} empty="No screen views yet." />
              <CountList title="Sessions by platform" counts={d.overview.platforms} label={(k) => PLATFORM_NAMES[k] ?? (k || 'Not given')} />
              <CountList title="Sessions by app version" counts={d.overview.versions} empty="No versions sent yet." />
              <CountList title="Sessions by device" counts={d.overview.devices} label={(k) => originLabel('device', k)} />
              <CountList title="Sessions by system" counts={d.overview.systems} label={(k) => k || 'Not known'} />
              <CountList title="First screens" counts={d.overview.firstScreens} empty="No screen views yet." />
            </Box>
          </Stack>
        )}
      </Loaded>
    </Stack>
  );
}
