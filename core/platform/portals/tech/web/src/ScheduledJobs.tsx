/** How the scheduled jobs of dashapp's own portals are doing, for the platform team. */
import { Card, formatDateTime } from '@dashapp/platform-ui';
import Chip from '@mui/material/Chip';
import MenuItem from '@mui/material/MenuItem';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { scheduledJobsPath, type JobStatus, type ScheduledJobs as Report } from './api.ts';
import { Loaded, Rows } from './common.tsx';

const SPANS = [[1, 'Today'], [7, 'Last 7 days'], [30, 'Last 30 days']] as const;

const STATUS: Record<JobStatus, { label: string; color: 'default' | 'success' | 'error' | 'warning' | 'info' }> = {
  ok: { label: 'Working', color: 'success' },
  running: { label: 'Running now', color: 'info' },
  waiting: { label: 'Waiting for its first run', color: 'default' },
  failing: { label: 'Failing', color: 'error' },
  overdue: { label: 'Late, not started', color: 'warning' },
  stalled: { label: 'Stalled, a run did not end', color: 'error' },
};

const when = (at: string | null) => (at ? formatDateTime(at) : '—');
const count = (n: number | null) => (n === null ? '—' : n);

export function ScheduledJobs({ org }: Readonly<{ org: string }>) {
  const [span, setSpan] = useState(7);
  return (
    <Card
      title="Scheduled jobs"
      action={
        <TextField select label="Failures in" value={span} onChange={(e) => setSpan(Number(e.target.value))} size="small" sx={{ minWidth: 150 }}>
          {SPANS.map(([n, label]) => <MenuItem key={n} value={n}>{label}</MenuItem>)}
        </TextField>
      }
    >
      <Loaded<Report> key={span} path={scheduledJobsPath(org, span)}>
        {({ jobs, problems }) => (
          <Stack spacing={1.5}>
            <Typography variant="body2" color={problems > 0 ? 'error' : 'text.secondary'} role="status">
              {problems === 0 ? 'No job has a problem.' : `${problems === 1 ? '1 job needs' : `${problems} jobs need`} a look.`}
            </Typography>
            <Rows
              label="Jobs"
              head={['Job', 'State', 'Runs', 'Failed', 'In a row', 'Last worked', 'Last run took', 'Last error']}
              empty="No job is known yet."
              rows={jobs.map((j) => ({
                key: j.id,
                cells: [
                  <div key="j">{j.job}<Typography variant="caption" color="text.secondary" component="div">{j.portal}</Typography></div>,
                  <Chip key="s" size="small" label={STATUS[j.status].label} color={STATUS[j.status].color} />,
                  count(j.runs), j.failures, count(j.consecutive), when(j.lastOk),
                  j.lastSeconds === null ? '—' : `${j.lastSeconds} s`,
                  j.lastError ? <div key="e">{j.lastError}<Typography variant="caption" color="text.secondary" component="div">{when(j.lastFailure)}</Typography></div> : '—',
                ],
              }))}
            />
            <Typography variant="caption" color="text.secondary">
              Tech sees every run of its own jobs. Another portal tells only of a run that failed, so its jobs show failures and no run count.
            </Typography>
          </Stack>
        )}
      </Loaded>
    </Card>
  );
}
