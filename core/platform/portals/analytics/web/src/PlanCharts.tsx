import { Card, ScrollBox } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableHead from '@mui/material/TableHead';
import TableRow from '@mui/material/TableRow';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { formatUnit } from './format.ts';
import { WithImage } from './PageChart.tsx';
import { halves } from './Shared.tsx';
import type { PlanChart } from './teamApi.ts';

/** Each line has its colour and its dashes, so that colour alone never tells them apart. */
const LOOKS = [
  ['primary.main', undefined],
  ['info.main', '8 4'],
  ['success.main', '2 4'],
  ['warning.main', '12 4 2 4'],
  ['error.main', '6 2'],
  ['text.primary', '1 3'],
  ['text.secondary', '16 4'],
  ['primary.dark', '4 8'],
] as const;

const W = 600;
const H = 220;
const LEFT = 8;
const known = (points: ReadonlyArray<number | null>) => points.filter((p) => p !== null);

/** A year, month by month: each line with its figure after the last month in words, or every month as a table. */
function Year({ chart, show }: Readonly<{ chart: PlanChart; show: (v: number | null) => string }>) {
  const [asTable, setAsTable] = useState(false);
  const all = chart.lines.flatMap((l) => known(l.points));
  const top = Math.max(0, ...all);
  const bottom = Math.min(0, ...all);
  const months = chart.lines[0]!.points.length;
  const x = (i: number) => LEFT + (i / (months - 1)) * (W - 2 * LEFT);
  const y = (v: number) => 10 + ((top - v) / (top - bottom || 1)) * (H - 20);
  const ends = chart.lines.map((l) => `${l.label} ${show(l.points.at(-1)!)}`).join(', ');
  return (
    <Card title={chart.title} action={<Button size="small" color="inherit" sx={{ minHeight: 44 }} aria-label={`${chart.title}: show the ${asTable ? 'chart' : 'table'}`} onClick={() => setAsTable(!asTable)}>{asTable ? 'Chart' : 'Table'}</Button>}>
      {asTable ? (
        <ScrollBox label={chart.title}>
          <Table size="small" aria-label={chart.title}>
            <TableHead><TableRow><TableCell>Month</TableCell>{chart.lines.map((l) => <TableCell key={l.key} align="right">{l.label}</TableCell>)}</TableRow></TableHead>
            <TableBody>
              {chart.lines[0]!.points.map((_, i) => (
                <TableRow key={x(i)}><TableCell>{i + 1}</TableCell>{chart.lines.map((l) => <TableCell key={l.key} align="right">{show(l.points[i]!)}</TableCell>)}</TableRow>
              ))}
            </TableBody>
          </Table>
        </ScrollBox>
      ) : (
        <>
          <Box component="svg" viewBox={`0 0 ${W} ${H}`} role="img" aria-label={`${chart.title}. After ${months} months: ${ends}.`} sx={{ width: '100%', height: 'auto', display: 'block' }}>
            <Box component="line" x1={0} x2={W} y1={y(0)} y2={y(0)} stroke="currentColor" sx={{ color: 'divider' }} />
            {chart.lines.filter((l) => known(l.points).length === months).map((l) => {
              const [color, dash] = LOOKS[chart.lines.indexOf(l)]!;
              return (
                <Box
                  key={l.key} component="polyline" fill="none" stroke="currentColor" strokeWidth={2.5} strokeDasharray={dash} sx={{ color }}
                  points={l.points.map((p, i) => `${x(i)},${y(p!)}`).join(' ')}
                />
              );
            })}
          </Box>
          <Stack direction="row" sx={{ justifyContent: 'space-between' }} aria-hidden>
            <Typography variant="caption" color="text.secondary">Month 1</Typography>
            <Typography variant="caption" color="text.secondary">{`Month ${months}`}</Typography>
          </Stack>
          <Typography variant="caption" component="p" sx={{ mt: 1 }}>{`After ${months} months`}</Typography>
          <Box component="ul" sx={{ m: 0, p: 0, listStyle: 'none' }}>
            {chart.lines.map((l, i) => (
              <Stack component="li" key={l.key} direction="row" spacing={1} sx={{ alignItems: 'center' }}>
                <Box component="svg" width={32} height={8} aria-hidden sx={{ flexShrink: 0, color: LOOKS[i]![0] }}><line x1={0} x2={32} y1={4} y2={4} stroke="currentColor" strokeWidth={2.5} strokeDasharray={LOOKS[i]![1]} /></Box>
                <Typography variant="body2" sx={{ flexGrow: 1, minWidth: 0, overflowWrap: 'anywhere' }}>{l.label}</Typography>
                <Typography variant="body2" sx={{ fontVariantNumeric: 'tabular-nums' }}>{show(l.points.at(-1)!)}</Typography>
              </Stack>
            ))}
          </Box>
        </>
      )}
    </Card>
  );
}

/** Figures side by side. Each bar has its name and figure as text, so the chart is its own table. */
function Compare({ chart, show }: Readonly<{ chart: PlanChart; show: (v: number | null) => string }>) {
  const most = Math.max(...chart.lines.map((l) => Math.abs(l.points[0] ?? 0))) || 1;
  return (
    <Card title={chart.title}>
      <Stack component="ul" role="list" spacing={1.5} sx={{ m: 0, p: 0, listStyle: 'none' }}>
        {chart.lines.map((l) => {
          const value = l.points[0]!;
          return (
            <Box component="li" key={l.key}>
              <Stack direction="row" spacing={1} sx={{ justifyContent: 'space-between' }}>
                <Typography component="span" variant="body2" sx={{ minWidth: 0, overflowWrap: 'anywhere' }}>{l.label}</Typography>
                <Typography component="span" variant="body2" sx={{ fontVariantNumeric: 'tabular-nums', color: value !== null && value < 0 ? 'error.main' : undefined }}>{show(value)}</Typography>
              </Stack>
              <Box aria-hidden sx={{ height: 10, borderRadius: 1, bgcolor: 'action.hover', mt: 0.5 }}>
                <Box sx={{ height: '100%', borderRadius: 1, width: `${(Math.abs(value ?? 0) / most) * 100}%`, bgcolor: value !== null && value < 0 ? 'error.main' : 'primary.main' }} />
              </Box>
            </Box>
          );
        })}
      </Stack>
    </Card>
  );
}

/** The charts of a growth plan. */
export function PlanCharts({ charts, currency }: Readonly<{ charts: PlanChart[]; currency: string }>) {
  return (
    <Box sx={halves}>
      {charts.map((chart) => {
        const Chart = chart.kind === 'year' ? Year : Compare;
        return <WithImage key={chart.title} name={chart.title}><Chart chart={chart} show={(v) => formatUnit(v, chart.unit, currency)} /></WithImage>;
      })}
    </Box>
  );
}
