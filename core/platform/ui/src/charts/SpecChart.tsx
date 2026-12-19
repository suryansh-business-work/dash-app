import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Card from '@mui/material/Card';
import CardContent from '@mui/material/CardContent';
import Stack from '@mui/material/Stack';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableHead from '@mui/material/TableHead';
import TableRow from '@mui/material/TableRow';
import Typography from '@mui/material/Typography';
import { ArcElement, BarElement, CategoryScale, Chart as ChartJS, Filler, Legend, LinearScale, LineElement, PointElement, Tooltip } from 'chart.js';
import { useState } from 'react';
import { Bar, Doughnut, Line } from 'react-chartjs-2';
import { t } from '../i18n/texts.ts';
import { formatValue } from '../format.ts';
import { useTheme } from '@mui/material/styles';
import { ScrollBox } from '../kit/ScrollBox.tsx';
import { paletteOf, tokens } from '../theme.ts';
import type { ChartSpec } from '../types.ts';
import { axisLabel, seriesColor, summarize } from './chartTheme.ts';

ChartJS.register(CategoryScale, LinearScale, BarElement, LineElement, PointElement, ArcElement, Filler, Tooltip, Legend);
ChartJS.defaults.font.family = tokens.font;
ChartJS.defaults.font.size = 13;

/** `fill`: as high as the box around it, with larger labels (a TV). */
type Props = Readonly<{ spec: ChartSpec; height?: number | 'fill' }>;

const FILL = { display: 'flex', flexDirection: 'column' } as const;
/** Labels of a chart on a TV: they grow with the text around them. */
const tvFont = () => ({ size: Math.round(Number.parseFloat(getComputedStyle(document.documentElement).fontSize) * 0.85) });

const prefersReducedMotion = () => typeof window.matchMedia === 'function' && window.matchMedia('(prefers-reduced-motion: reduce)').matches;

/** Renders a server chart spec with Chart.js, with a text takeaway and a "Table" alternative. */
export function SpecChart({ spec, height = 240 }: Props) {
  const [asTable, setAsTable] = useState(false);
  const theme = useTheme();
  const mode = theme.palette.mode === 'dark' ? 'dark' : 'light';
  const c = paletteOf(theme);
  const summary = summarize(spec);
  const fill = height === 'fill';
  const empty = summary === t('No data yet.');
  // A doughnut is only for up to six parts of a whole; otherwise bars read better.
  const type = spec.type === 'doughnut' && spec.labels.length > 6 ? 'bar' : spec.type;
  const fmt = (value: number) => formatValue(value, spec.format, spec.currency);
  const labels = spec.labels.map((label) => axisLabel(spec, label));
  const single = spec.series.length === 1;

  const datasets = spec.series.map((series, index) => {
    const color = seriesColor(index, mode);
    if (type === 'line') return { label: series.label, data: series.data, borderColor: color, backgroundColor: `${color}1A`, borderWidth: 2, fill: single, tension: 0.3, pointRadius: 0, pointHoverRadius: 3 };
    if (type === 'doughnut') return { label: series.label, data: series.data, backgroundColor: spec.labels.map((_, i) => seriesColor(i, mode)), borderColor: c.card, borderWidth: 2 };
    return { label: series.label, data: series.data, backgroundColor: color, borderRadius: 2, maxBarThickness: 22 };
  });
  const valueAxis = { beginAtZero: true, grid: { color: c.border }, border: { display: false }, ticks: { color: c.textMuted, precision: 0, callback: (value: string | number) => fmt(Number(value)) } };
  const categoryAxis = { grid: { display: false }, ticks: { color: c.textMuted, maxTicksLimit: spec.axis === 'date' ? 8 : 12, autoSkip: true } };
  const options = {
    responsive: true,
    ...(fill && { font: tvFont() }),
    maintainAspectRatio: false,
    animation: prefersReducedMotion() ? (false as const) : undefined,
    interaction: { mode: type === 'doughnut' ? ('nearest' as const) : ('index' as const), intersect: false },
    plugins: {
      legend: { display: type === 'doughnut' || !single, position: 'bottom' as const, labels: { color: c.textSecondary, boxWidth: 8, boxHeight: 8 } },
      tooltip: { callbacks: { label: (item: { dataset: { label?: string }; raw: unknown; label: string }) => `${type === 'doughnut' ? item.label : item.dataset.label ?? ''}: ${fmt(Number(item.raw))}` } },
    },
    scales: type === 'doughnut' ? {} : { x: categoryAxis, y: valueAxis },
  };
  const data = { labels, datasets };
  const named = { 'aria-label': `${spec.title}. ${summary}` };

  return (
    <Card sx={{ height: '100%', minWidth: 0, ...(fill && { ...FILL, minHeight: 0 }) }}>
      <CardContent sx={fill ? { ...FILL, flexGrow: 1, minHeight: 0 } : undefined}>
        <Stack direction="row" spacing={1} sx={{ alignItems: 'flex-start' }}>
          <Box sx={{ flexGrow: 1, minWidth: 0 }}>
            <Typography variant="h3">{spec.title}</Typography>
            <Typography variant="caption" component="p">{spec.description}</Typography>
          </Box>
          {!empty && !fill && <Button size="small" color="inherit" onClick={() => setAsTable(!asTable)}>{asTable ? t('Chart') : t('Table')}</Button>}
        </Stack>
        <Typography variant="body2" sx={{ my: 0.75, fontWeight: 500 }}>{summary}</Typography>
        {empty && (
          <Box sx={{ ...(fill ? { flexGrow: 1 } : { height: height / 2 }), display: 'grid', placeItems: 'center', border: 1, borderColor: 'divider', borderStyle: 'dashed', borderRadius: 1 }}>
            <Typography variant="caption">{t('Add records to see this chart.')}</Typography>
          </Box>
        )}
        {!empty && !asTable && (
          <Box sx={{ ...(fill ? { flexGrow: 1, minHeight: 0 } : { height }), position: 'relative' }}>
            {type === 'line' && <Line {...named} data={data} options={options} />}
            {type === 'bar' && <Bar {...named} data={data} options={options} />}
            {type === 'doughnut' && <Doughnut {...named} data={data} options={{ ...options, cutout: '62%' }} />}
          </Box>
        )}
        {!empty && asTable && (
          <ScrollBox label={spec.title} sx={{ maxHeight: height, overflow: 'auto' }}>
            <Table stickyHeader>
              <TableHead>
                <TableRow>
                  <TableCell>{spec.axis === 'date' ? t('Date') : t('Category')}</TableCell>
                  {spec.series.map((s) => <TableCell key={s.key} align="right">{s.label}</TableCell>)}
                </TableRow>
              </TableHead>
              <TableBody>
                {labels.map((label, i) => (
                  <TableRow key={spec.labels[i]}>
                    <TableCell>{label}</TableCell>
                    {spec.series.map((s) => <TableCell key={s.key} align="right" sx={{ fontVariantNumeric: 'tabular-nums' }}>{fmt(s.data[i] ?? 0)}</TableCell>)}
                  </TableRow>
                ))}
              </TableBody>
            </Table>
          </ScrollBox>
        )}
      </CardContent>
    </Card>
  );
}

/** Charts in a responsive two-column grid. */
export function ChartGrid({ charts }: Readonly<{ charts: ChartSpec[] }>) {
  return (
    <Box sx={{ display: 'grid', gridTemplateColumns: { xs: 'minmax(0, 1fr)', lg: 'repeat(2, minmax(0, 1fr))' }, gap: 2 }}>
      {charts.map((chart) => <SpecChart key={chart.id} spec={chart} />)}
    </Box>
  );
}
