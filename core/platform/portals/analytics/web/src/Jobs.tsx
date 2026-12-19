import {
  Card, type DataColumn, DataTable, errorMessage, FormDialog, FormText, KeyValues, notifyError, notifySuccess, request, rules, SectionHeader, StatusChip, UrlTabs, useApi, usePortal, useSchemaForm, y,
} from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Dialog from '@mui/material/Dialog';
import DialogActions from '@mui/material/DialogActions';
import DialogContent from '@mui/material/DialogContent';
import DialogTitle from '@mui/material/DialogTitle';
import Pagination from '@mui/material/Pagination';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useMemo, useState } from 'react';
import { analyticsApi, type Job, type JobRun, type OrgStorage } from './api.ts';
import { formatBytes } from './bytes.ts';
import { formatDuration, when } from './format.ts';
import { Loaded } from './Shared.tsx';

const OUTCOMES = {
  done: ['Done', 'good'],
  failed: ['Failed', 'bad'],
  running: ['Running', 'info'],
  stopped: ['Cut off', 'warn'],
} as const;

function Outcome({ run }: Readonly<{ run: JobRun }>) {
  const [label, tone] = OUTCOMES[run.outcome];
  return <StatusChip label={label} tone={tone} />;
}

/** "Every 5 min", "Every 24 h". */
export const everyLine = (seconds: number) => `Every ${formatDuration(seconds * 1000)}`;

/** What one run did, and who asked for it. */
export function runLine(run: JobRun): string {
  const said = run.detail || (run.outcome === 'stopped' ? 'The server stopped before it ended.' : '');
  return [said, run.by && `Asked for by ${run.by}.`].filter(Boolean).join(' ');
}

function Runs({ job, onClose }: Readonly<{ job: Job; onClose: () => void }>) {
  const { org } = usePortal();
  const [page, setPage] = useState(1);
  const state = useApi<{ title: string; total: number; pageSize: number; runs: JobRun[] }>(`${analyticsApi(org.slug, `jobs/${job.key}/runs`)}?page=${page}`);
  return (
    <Dialog open fullWidth maxWidth="sm" onClose={onClose} aria-labelledby="runs-title">
      <DialogTitle id="runs-title">{`Runs: ${job.title}`}</DialogTitle>
      <DialogContent>
        <Loaded state={state}>
          {(d) => (
            <Stack spacing={1.5}>
              {d.total === 0 && <Typography variant="body2">It has not run yet.</Typography>}
              <Stack component="ul" role="list" spacing={1.5} sx={{ m: 0, p: 0, listStyle: 'none' }}>
                {d.runs.map((r) => (
                  <li key={r.id}>
                    <Stack direction="row" useFlexGap sx={{ gap: 1, flexWrap: 'wrap', alignItems: 'center' }}>
                      <Outcome run={r} />
                      <Typography variant="body2">{when(r.startedAt)}</Typography>
                      {r.tookMs !== null && <Typography variant="caption" color="text.secondary">{`took ${formatDuration(r.tookMs)}`}</Typography>}
                    </Stack>
                    <Typography variant="body2" color="text.secondary" sx={{ overflowWrap: 'anywhere' }}>{runLine(r)}</Typography>
                  </li>
                ))}
              </Stack>
              {d.total > d.pageSize && <Pagination count={Math.ceil(d.total / d.pageSize)} page={page} onChange={(_, p) => setPage(p)} aria-label="Pages of runs" />}
            </Stack>
          )}
        </Loaded>
      </DialogContent>
      <DialogActions><Button color="inherit" onClick={onClose}>Close</Button></DialogActions>
    </Dialog>
  );
}

function JobList() {
  const { org } = usePortal();
  const state = useApi<{ jobs: Job[]; keptDays: number }>(analyticsApi(org.slug, 'jobs'));
  const [open, setOpen] = useState<Job | null>(null);
  const run = async (job: Job) => {
    try {
      await request(analyticsApi(org.slug, `jobs/${job.key}/run`), { method: 'POST' });
      notifySuccess(`${job.title} starts in a moment. Refresh to see how it went.`);
    } catch (error) {
      notifyError(errorMessage(error));
    }
    state.reload();
  };
  return (
    <Loaded state={state}>
      {(d) => (
        <Stack spacing={2}>
          <Stack direction="row" useFlexGap sx={{ gap: 1, flexWrap: 'wrap', alignItems: 'center', justifyContent: 'space-between' }}>
            <Typography variant="body2" color="text.secondary">{`Runs of the last ${d.keptDays} days are kept.`}</Typography>
            <Button color="inherit" variant="outlined" onClick={state.reload}>Refresh</Button>
          </Stack>
          {d.jobs.map((j) => (
            <Card key={j.key} title={j.title} action={j.last && <Outcome run={j.last} />}>
              <Stack spacing={1.5}>
                <Typography variant="body2" color="text.secondary">{j.about}</Typography>
                <KeyValues
                  columns={3}
                  items={[
                    ['Runs', everyLine(j.everySeconds)],
                    ['Next', j.running ? 'Running now' : when(j.nextAt)],
                    ['Last', j.last ? when(j.last.startedAt) : 'Not yet'],
                    ['Last run said', j.last ? runLine(j.last) : '—'],
                    ['Runs kept', j.runs.toLocaleString()],
                    ['Of those failed', j.failed.toLocaleString()],
                  ]}
                />
                <Stack direction="row" spacing={1}>
                  <Button variant="outlined" color="inherit" disabled={j.running} aria-label={`Run now: ${j.title}`} onClick={() => void run(j)}>Run now</Button>
                  <Button color="inherit" aria-label={`See runs: ${j.title}`} onClick={() => setOpen(j)}>See runs</Button>
                </Stack>
              </Stack>
            </Card>
          ))}
          {open && <Runs job={open} onClose={() => setOpen(null)} />}
        </Stack>
      )}
    </Loaded>
  );
}

const limitSchema = y.object({
  megabytes: y.string().defined().trim().matches(/^$|^[1-9]\d{0,7}$/, 'Use a whole number from 1, or nothing for no limit.'),
  reason: rules.text(300).required('Say why').min(3, 'Say why'),
});

function LimitDialog({ of, onClose, onSaved }: Readonly<{ of: OrgStorage; onClose: () => void; onSaved: () => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(limitSchema, {
    defaultValues: { megabytes: of.limit ? String(Math.round(of.limit.bytes / 1024 ** 2)) : '', reason: '' },
    onSubmit: async (v) => {
      await request(analyticsApi(org.slug, 'storage/all'), { method: 'PUT', body: { org: of.org, megabytes: v.megabytes ? Number(v.megabytes) : null, reason: v.reason } });
      notifySuccess(v.megabytes ? `${of.name} has a limit of ${v.megabytes} MB.` : `${of.name} has no limit.`);
      onSaved();
      onClose();
    },
  });
  return (
    <FormDialog title={`Storage limit of ${of.name}`} form={form} onClose={onClose}>
      <Typography variant="body2" color="text.secondary">Owners and admins are mailed at 80% and at 100%. Nothing is deleted or refused by itself.</Typography>
      <FormText name="megabytes" label="Limit in MB" hint="Nothing for no limit." slotProps={{ htmlInput: { inputMode: 'numeric' } }} />
      <FormText name="reason" label="Why" hint="The organization sees it." />
    </FormDialog>
  );
}

function AllStorage() {
  const { org } = usePortal();
  const state = useApi<{ bytes: number; organizations: OrgStorage[] }>(analyticsApi(org.slug, 'storage/all'));
  const [open, setOpen] = useState<OrgStorage | null>(null);
  const columns = useMemo<Array<DataColumn<OrgStorage>>>(() => [
    { field: 'name', header: 'Organization', render: (o) => <>{o.name}<Typography variant="caption" component="div" color="text.secondary">{o.org}</Typography></> },
    { field: 'bytes', header: 'Stored', type: 'number', render: (o) => formatBytes(o.bytes) },
    { field: 'limit', header: 'Limit', type: 'number', value: (o) => o.limit?.bytes ?? null, render: (o) => (o.limit ? formatBytes(o.limit.bytes) : 'None') },
    {
      field: 'used', header: 'Used', type: 'number', value: (o) => o.limit?.percent ?? null,
      render: (o) => (o.limit ? <StatusChip label={`${o.limit.percent}%`} tone={TONES[o.limit.step]!} /> : '—'),
    },
    { field: 'countedAt', header: 'Counted', value: (o) => o.countedAt ?? '', render: (o) => when(o.countedAt) },
    {
      field: 'do', header: '', sortable: false, filterable: false, hideable: false, exportable: false,
      render: (o) => <Button size="small" color="inherit" aria-label={`Set limit of ${o.name}`} onClick={() => setOpen(o)}>Set limit</Button>,
    },
  ], []);
  return (
    <Loaded state={state}>
      {(d) => (
        <>
          <Typography variant="body2" sx={{ mb: 1 }}>{`Together they store ${formatBytes(d.bytes)} in Analytics.`}</Typography>
          <DataTable tableId="analytics-storage" ariaLabel="Storage of organizations" columns={columns} rows={d.organizations} getRowId={(o) => o.org} savedViews={false} exportFormats={[]} emptyText="No organization yet." />
          {open && <LimitDialog of={open} onClose={() => setOpen(null)} onSaved={state.reload} />}
        </>
      )}
    </Loaded>
  );
}

const TONES: Record<number, 'good' | 'warn' | 'bad'> = { 0: 'good', 80: 'warn', 100: 'bad' };

/** For the platform team: the portal's repeating work, and what every organization stores. */
export function Jobs({ title }: Readonly<{ title: string }>) {
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="What Analytics does by itself, how it went, and how much every organization stores." />
      <UrlTabs
        label="Jobs"
        items={[
          { value: 'jobs', label: 'Jobs', content: <JobList /> },
          { value: 'storage', label: 'Storage', content: <AllStorage /> },
        ]}
      />
    </Stack>
  );
}
