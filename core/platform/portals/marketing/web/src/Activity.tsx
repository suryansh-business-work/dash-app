/** Activity: every automation run (publishing, app messages, sequences, audience refreshes, link sweeps), newest first. */
import { formatDateTime, SectionHeader, useApi, usePortal } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Collapse from '@mui/material/Collapse';
import MenuItem from '@mui/material/MenuItem';
import Paper from '@mui/material/Paper';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { runsPath, type Runs } from './api.ts';
import { RunDrawer } from './RunDrawer.tsx';
import { Empty, Loading, Problem, Status } from './common.tsx';

const WORKFLOWS: Record<string, string> = {
  publishing: 'Publishing', messages: 'App messages', outreach: 'Outreach', audiences: 'Audience lists', links: 'Links',
};

export function Activity({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const [status, setStatus] = useState('');
  const [page, setPage] = useState(1);
  const runs = useApi<Runs>(runsPath(org.slug, status, page));
  const [open, setOpen] = useState<string | null>(null);
  const [seen, setSeen] = useState<string | null>(null);

  const r = runs.data;
  const pages = r ? Math.max(1, Math.ceil(r.total / r.pageSize)) : 1;
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="Every automation and agent run, newest first." />
      <Stack direction="row" spacing={1} sx={{ alignItems: 'center' }}>
        <TextField select label="Status" value={status} onChange={(e) => { setStatus(e.target.value); setPage(1); }} size="small" sx={{ width: 200 }}>
          <MenuItem value="">Any</MenuItem>
          <MenuItem value="running">Running</MenuItem>
          <MenuItem value="completed">Completed</MenuItem>
          <MenuItem value="partial">Partly done</MenuItem>
          <MenuItem value="failed">Failed</MenuItem>
          <MenuItem value="cancelled">Stopped</MenuItem>
        </TextField>
        {r && r.failedThisWeek > 0 && <Typography variant="body2" color="error">{r.failedThisWeek} failed this week</Typography>}
      </Stack>
      {runs.loading && !r && <Loading />}
      {runs.error && !r && <Problem error={runs.error} retry={runs.reload} />}
      {r && r.items.length === 0 && <Empty>No runs yet. They appear here as soon as something is published, synced, searched or sent.</Empty>}
      {r?.items.map((run) => (
        <Paper key={run.id} variant="outlined" sx={{ p: 1.5 }}>
          <Stack direction="row" spacing={1} sx={{ alignItems: 'center', flexWrap: 'wrap' }}>
            <Status value={run.status} />
            <Typography variant="body2" sx={{ fontWeight: 600, flex: 1 }}>{run.name}</Typography>
            <Typography variant="caption" color="text.secondary">{WORKFLOWS[run.workflow] ?? run.workflow} · {run.trigger === 'schedule' ? 'On schedule' : 'By hand'} · {formatDateTime(run.startedAt)} · {run.seconds}s</Typography>
            <Button size="small" onClick={() => setSeen(run.id)} aria-label={`Details of ${run.name}`}>Details</Button>
            <Button size="small" onClick={() => setOpen(open === run.id ? null : run.id)} aria-expanded={open === run.id}>
              {open === run.id ? 'Hide steps' : `${run.steps.length} step${run.steps.length === 1 ? '' : 's'}`}
            </Button>
          </Stack>
          <Collapse in={open === run.id} unmountOnExit>
            <Stack component="ul" spacing={0.5} sx={{ pl: 2, mt: 1 }}>
              {run.steps.map((s, i) => (
                <Typography component="li" key={`${run.id}-${i}`} variant="body2" color={s.ok ? 'text.primary' : 'error'}>
                  {s.label}: {s.detail}
                </Typography>
              ))}
            </Stack>
          </Collapse>
        </Paper>
      ))}
      {r && pages > 1 && (
        <Stack direction="row" spacing={1} sx={{ alignItems: 'center' }}>
          <Button disabled={page <= 1} onClick={() => setPage(page - 1)}>Newer</Button>
          <Typography variant="body2">Page {page} of {pages}</Typography>
          <Button disabled={page >= pages} onClick={() => setPage(page + 1)}>Older</Button>
        </Stack>
      )}
      {seen && <RunDrawer id={seen} onClose={() => setSeen(null)} onChanged={runs.reload} />}
    </Stack>
  );
}
