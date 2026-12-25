import Refresh from '@mui/icons-material/Refresh';
import { Alert, Box, Button, Card, CardContent, IconButton, Skeleton, Stack, Table, TableBody, TableCell, TableHead, TableRow, ToggleButton, ToggleButtonGroup, Tooltip as MuiTooltip, Typography, useTheme } from '@mui/material';
import { CategoryScale, Chart as ChartJS, Filler, Legend, LinearScale, LineElement, PointElement, Tooltip } from 'chart.js';
import { useMemo, useState } from 'react';
import { Line } from 'react-chartjs-2';
import type { ProjectAnalytics } from '../../../server/analytics.ts';
import { useApi } from '../../api.ts';
import { formatDay, formatDateTime } from '../../dates.tsx';
import { accent } from '../../theme.ts';

ChartJS.register(CategoryScale, LinearScale, PointElement, LineElement, Filler, Tooltip, Legend);

const IOS_COLOR = '#6EA8FE';
const sum = (values: number[]) => values.reduce((total, value) => total + value, 0);

function Kpi({ label, value, hint }: Readonly<{ label: string; value: string; hint: string }>) {
  return (
    <Card>
      <CardContent>
        <Typography variant="body2" color="text.secondary">{label}</Typography>
        <Typography variant="h5" component="p" sx={{ my: 0.5 }}>{value}</Typography>
        <Typography variant="caption" color="text.secondary">{hint}</Typography>
      </CardContent>
    </Card>
  );
}

/** Downloads and installs per day for one app, from App Store Connect sales reports and Play Console install reports. */
export function AnalyticsTab({ projectId }: Readonly<{ projectId: string }>) {
  const theme = useTheme();
  const [days, setDays] = useState(30);
  const [asTable, setAsTable] = useState(false);
  const { data, error, loading, reload } = useApi<ProjectAnalytics>(`/projects/${projectId}/analytics?days=${days}`);

  const merged = useMemo(() => {
    const byDate = new Map<string, { ios: number | null; android: number | null }>();
    for (const point of data?.ios.points ?? []) byDate.set(point.date, { ios: point.downloads, android: byDate.get(point.date)?.android ?? null });
    for (const point of data?.android.points ?? []) byDate.set(point.date, { ios: byDate.get(point.date)?.ios ?? null, android: point.installs });
    return [...byDate.entries()].sort(([a], [b]) => a.localeCompare(b)).map(([date, value]) => ({ date, ...value }));
  }, [data]);

  const nf = new Intl.NumberFormat();
  const iosTotal = data?.ios.points ? sum(data.ios.points.map((p) => p.downloads)) : null;
  const androidTotal = data?.android.points ? sum(data.android.points.map((p) => p.installs)) : null;
  const androidNet = data?.android.points ? sum(data.android.points.map((p) => p.installs - p.uninstalls)) : null;
  const active = data?.android.points?.at(-1)?.activeDevices ?? null;

  const chartData = {
    labels: merged.map((row) => formatDay(row.date)),
    datasets: [
      { label: 'iOS downloads', data: merged.map((row) => row.ios), borderColor: IOS_COLOR, backgroundColor: `${IOS_COLOR}22`, fill: true, tension: 0.3, pointRadius: 0, spanGaps: true },
      { label: 'Android installs', data: merged.map((row) => row.android), borderColor: accent.main, backgroundColor: `${accent.main}22`, fill: true, tension: 0.3, pointRadius: 0, spanGaps: true },
    ],
  };
  const reducedMotion = window.matchMedia('(prefers-reduced-motion: reduce)').matches;
  const options = {
    responsive: true, maintainAspectRatio: false, animation: reducedMotion ? (false as const) : undefined,
    interaction: { mode: 'index' as const, intersect: false },
    plugins: { legend: { labels: { color: theme.palette.text.secondary, boxWidth: 12 } } },
    scales: {
      x: { grid: { display: false }, ticks: { color: theme.palette.text.secondary, maxTicksLimit: 8 } },
      y: { beginAtZero: true, grid: { color: theme.palette.divider }, ticks: { color: theme.palette.text.secondary, precision: 0 } },
    },
  };

  return (
    <Stack spacing={2.5}>
      <Stack direction="row" spacing={1} sx={{ alignItems: 'center', flexWrap: 'wrap', gap: 1 }}>
        <ToggleButtonGroup size="small" exclusive value={days} onChange={(_, value: number | null) => value && setDays(value)} aria-label="Date range">
          {[7, 30, 90].map((value) => <ToggleButton key={value} value={value}>{value} days</ToggleButton>)}
        </ToggleButtonGroup>
        <Box sx={{ flexGrow: 1 }} />
        {data && <Typography variant="caption" color="text.secondary">Updated {formatDateTime(data.generatedAt)}</Typography>}
        <MuiTooltip title="Refresh"><IconButton onClick={() => void reload()} disabled={loading} aria-label="Refresh analytics"><Refresh fontSize="small" /></IconButton></MuiTooltip>
      </Stack>
      {error && <Alert severity="error" action={<Button onClick={() => void reload()}>Retry</Button>}>{error}</Alert>}
      {!data && !error && <Skeleton variant="rounded" height={360} />}
      {data && (
        <>
          <Box sx={{ display: 'grid', gridTemplateColumns: { xs: '1fr 1fr', md: 'repeat(4, 1fr)' }, gap: 2 }}>
            <Kpi label="iOS downloads" value={iosTotal === null ? '—' : nf.format(iosTotal)} hint="First-time downloads; reports lag about 2 days" />
            <Kpi label="Android installs" value={androidTotal === null ? '—' : nf.format(androidTotal)} hint="Device installs in the period" />
            <Kpi label="Android net installs" value={androidNet === null ? '—' : nf.format(androidNet)} hint="Installs minus uninstalls" />
            <Kpi label="Android active devices" value={active === null ? '—' : nf.format(active)} hint="Latest day in the report" />
          </Box>
          {data.ios.error && <Alert severity="warning">iOS: {data.ios.error}</Alert>}
          {data.android.error && <Alert severity="warning">Android: {data.android.error}</Alert>}
          <Card>
            <CardContent>
              <Stack direction="row" sx={{ alignItems: 'center', mb: 1 }}>
                <Typography variant="h6" component="h3" sx={{ flexGrow: 1 }}>Downloads per day</Typography>
                <Button variant="outlined" onClick={() => setAsTable(!asTable)}>{asTable ? 'View as chart' : 'View as table'}</Button>
              </Stack>
              {merged.length === 0 && <Typography color="text.secondary">No report data for this period yet.</Typography>}
              {merged.length > 0 && !asTable && (
                <Box sx={{ height: 300 }}><Line data={chartData} options={options} role="img" aria-label={`Downloads per day over the last ${days} days`} /></Box>
              )}
              {merged.length > 0 && asTable && (
                <Box sx={{ maxHeight: 300, overflowY: 'auto' }}>
                  <Table stickyHeader>
                    <TableHead><TableRow><TableCell>Date</TableCell><TableCell align="right">iOS downloads</TableCell><TableCell align="right">Android installs</TableCell></TableRow></TableHead>
                    <TableBody>
                      {merged.map((row) => (
                        <TableRow key={row.date}>
                          <TableCell>{formatDay(row.date)}</TableCell>
                          <TableCell align="right">{row.ios === null ? '—' : nf.format(row.ios)}</TableCell>
                          <TableCell align="right">{row.android === null ? '—' : nf.format(row.android)}</TableCell>
                        </TableRow>
                      ))}
                    </TableBody>
                  </Table>
                </Box>
              )}
            </CardContent>
          </Card>
        </>
      )}
    </Stack>
  );
}
