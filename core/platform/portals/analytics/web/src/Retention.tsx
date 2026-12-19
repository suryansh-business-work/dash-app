import { Card, ScrollBox, SectionHeader, usePortal, useApi } from '@dashapp/platform-ui';
import FormControlLabel from '@mui/material/FormControlLabel';
import MenuItem from '@mui/material/MenuItem';
import Stack from '@mui/material/Stack';
import Switch from '@mui/material/Switch';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableHead from '@mui/material/TableHead';
import TableRow from '@mui/material/TableRow';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { analyticsApi, type RetentionAnswer } from './api.ts';
import { formatFigure } from './format.ts';
import { WithImage } from './PageChart.tsx';
import { PeriodBar, usePeriod } from './Period.tsx';
import { Loaded, Truncated } from './Shared.tsx';

/** A cell's shade: the brand accent, stronger as more people came back. */
const shade = (v: number | null) => (v === null ? 'transparent' : `rgb(209 15 73 / ${Math.min(0.08 + v / 100, 0.7).toFixed(2)})`);

/** Retention: of the people who started in a week or on a day, how many came back after 1, 3, 7… days or weeks. */
export function Retention({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const { period, setPeriod, query } = usePeriod({ days: 90, platform: 'all' });
  const [basis, setBasis] = useState('first-seen');
  const [weekly, setWeekly] = useState(true);
  const state = useApi<RetentionAnswer>(`${analyticsApi(org.slug, 'retention')}?${query}&basis=${basis}&weekly=${weekly}`);
  const unit = weekly ? 'Week' : 'Day';
  return (
    <Stack spacing={2}>
      <SectionHeader
        title={title}
        description="Cohorts by the day or week people started, and the share seen again after each step. A blank cell is still to come."
        actions={<PeriodBar value={period} onChange={setPeriod} platforms />}
      />
      <Stack direction="row" sx={{ gap: 2, flexWrap: 'wrap', alignItems: 'center' }}>
        <TextField select size="small" label="Started when" value={basis} onChange={(e) => setBasis(e.target.value)} sx={{ minWidth: 200 }}>
          <MenuItem value="first-seen">First seen in the app</MenuItem>
          <MenuItem value="signed-up">Signed up (sign_up event)</MenuItem>
        </TextField>
        <FormControlLabel control={<Switch checked={weekly} onChange={(e) => setWeekly(e.target.checked)} />} label="Weekly cohorts" />
      </Stack>
      <Loaded state={state}>
        {(d) => (
          <Stack spacing={2}>
            <Truncated truncated={d.truncated} />
            <Card title="Cohorts">
              {d.retention.rows.length === 0 ? (
                <Typography variant="body2" color="text.secondary">Nobody started in this period.</Typography>
              ) : (
                <WithImage name="Cohorts" part="table"><ScrollBox label="Cohorts">
                  <Table size="small" aria-label="Cohorts">
                    <TableHead>
                      <TableRow>
                        <TableCell>Cohort</TableCell>
                        <TableCell align="right">People</TableCell>
                        {d.retention.offsets.map((o) => <TableCell key={o} align="right">{unit} {o}</TableCell>)}
                      </TableRow>
                    </TableHead>
                    <TableBody>
                      {d.retention.rows.map((r) => (
                        <TableRow key={r.cohort}>
                          <TableCell>{r.cohort}</TableCell>
                          <TableCell align="right">{r.size}</TableCell>
                          {r.retained.map((v, i) => (
                            <TableCell key={d.retention.offsets[i]} align="right" sx={{ bgcolor: shade(v) }}>{v === null ? '' : formatFigure(v, 'percent')}</TableCell>
                          ))}
                        </TableRow>
                      ))}
                      <TableRow>
                        <TableCell sx={{ fontWeight: 600 }}>Average</TableCell>
                        <TableCell />
                        {d.retention.average.map((v, i) => <TableCell key={d.retention.offsets[i]} align="right" sx={{ fontWeight: 600 }}>{v === null ? '' : formatFigure(v, 'percent')}</TableCell>)}
                      </TableRow>
                    </TableBody>
                  </Table>
                </ScrollBox></WithImage>
              )}
            </Card>
          </Stack>
        )}
      </Loaded>
    </Stack>
  );
}
