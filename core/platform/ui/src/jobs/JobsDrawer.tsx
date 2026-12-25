import Close from '@mui/icons-material/Close';
import WorkHistory from '@mui/icons-material/WorkHistoryOutlined';
import Alert from '@mui/material/Alert';
import Badge from '@mui/material/Badge';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import CircularProgress from '@mui/material/CircularProgress';
import Drawer from '@mui/material/Drawer';
import IconButton from '@mui/material/IconButton';
import LinearProgress from '@mui/material/LinearProgress';
import Paper from '@mui/material/Paper';
import Stack from '@mui/material/Stack';
import Tooltip from '@mui/material/Tooltip';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { Link as RouterLink } from 'react-router-dom';
import { orgApi } from '../api.ts';
import { numberText } from '../i18n/formats.ts';
import { msg, t, tn } from '../i18n/texts.ts';
import { canManage, usePortal } from '../context.ts';
import { canUndo, IMPORT_LIST } from '../engine/bulk.ts';
import { isJobActive, jobProcessed, useJobs, type Job, type JobsState, type JobStatus } from '../engine/jobs.ts';
import { notifyError, notifySuccess } from '../feedback/notify.tsx';
import { StatusChip, type Tone } from '../kit/display.tsx';

const STATUS: Readonly<Record<JobStatus, { label: string; tone: Tone }>> = {
  running: { label: msg('Running'), tone: 'info' },
  completed: { label: msg('Done'), tone: 'good' },
  failed: { label: msg('Failed'), tone: 'bad' },
  cancelled: { label: msg('Cancelled'), tone: 'warn' },
};

/** "120 of 240 · 3 failed" */
export function jobCounts(job: Job): string {
  const done = jobProcessed(job);
  const parts = [job.total > 0 ? t('{{done}} of {{total}}', { done: numberText(done), total: numberText(job.total) }) : t('{{count}} done', { count: numberText(done) })];
  if (job.failed > 0) parts.push(t('{{count}} failed', { count: numberText(job.failed) }));
  return parts.join(' · ');
}

/** The kind's own counters: "found 12 · saved 10". */
export const jobStats = (job: Pick<Job, 'stats'>): string => Object.entries(job.stats).map(([name, n]) => `${name} ${numberText(n)}`).join(' · ');

type CardProps = Readonly<{
  job: Job;
  /** Shown when the job may be cancelled (`job.canCancel`). */
  onCancel?: (id: string) => Promise<unknown>;
  /** Starts a failed, cancelled or partly failed job again (a new job). */
  onRetry?: (id: string) => Promise<unknown>;
  /** Hides a finished job. */
  onDismiss?: (id: string) => Promise<unknown>;
  /** Brings back what a delete of many records took, while it can still be undone. */
  onUndo?: (id: string) => Promise<unknown>;
  /** Where the rows an import could not take download. */
  toFix?: string;
}>;

/** One background job: label, status, progress bar, counts, the kind's counters, failures, and Cancel / Retry / Undo / Dismiss. */
export function JobProgressCard({ job, onCancel, onRetry, onDismiss, onUndo, toFix }: CardProps) {
  const [busy, setBusy] = useState(false);
  const active = isJobActive(job);
  const status = STATUS[job.status];
  const stats = jobStats(job);
  const run = async (fn: (id: string) => Promise<unknown>, problem: string) => {
    setBusy(true);
    try {
      await fn(job.id);
    } catch (err) {
      notifyError(t(problem, { message: (err as Error).message }));
    } finally {
      setBusy(false);
    }
  };
  const retryable = job.status === 'failed' || job.status === 'cancelled' || (job.status === 'completed' && job.failed > 0);
  return (
    <Paper variant="outlined" component="article" aria-label={job.label} sx={{ p: 1.5 }}>
      <Stack direction="row" sx={{ alignItems: 'flex-start', gap: 1 }}>
        <Typography variant="body2" sx={{ fontWeight: 600, flexGrow: 1 }}>{job.label}</Typography>
        <StatusChip label={t(status.label)} tone={status.tone} />
      </Stack>
      {active && <LinearProgress variant={job.percent === null ? 'indeterminate' : 'determinate'} value={(job.percent ?? 0) * 100} aria-label={t('{{job}} progress', { job: job.label })} sx={{ my: 1 }} />}
      <Typography variant="caption" color="text.secondary" component="p" sx={{ mt: active ? 0 : 0.5 }}>{jobCounts(job)}</Typography>
      {stats && <Typography variant="caption" color="text.secondary" component="p">{stats}</Typography>}
      {job.errorMessage && <Alert severity={job.status === 'cancelled' ? 'warning' : 'error'} sx={{ mt: 1, py: 0 }}>{job.errorMessage}</Alert>}
      {job.failures.length > 0 && (
        <Box component="details" sx={{ mt: 1, fontSize: 13 }}>
          <Box component="summary" sx={{ cursor: 'pointer' }}>{t('Failures ({{count}})', { count: job.failures.length })}</Box>
          <Box component="ul" sx={{ pl: 2.5, my: 0.5 }}>
            {job.failures.map((f, i) => <li key={`${f.id}-${i}`}>{f.id ? <strong>{f.id}: </strong> : null}{f.message}</li>)}
          </Box>
        </Box>
      )}
      <Stack direction="row" sx={{ gap: 1, mt: 1, justifyContent: 'flex-end' }}>
        {job.url && <Button size="small" color="inherit" component={RouterLink} to={job.url}>{t('Open')}</Button>}
        {toFix && job.kind === IMPORT_LIST && job.mine && job.failed > 0 && !active && <Button size="small" color="inherit" href={toFix}>{t('Download the rows to fix')}</Button>}
        {job.canCancel && onCancel && <Button size="small" color="inherit" disabled={busy} onClick={() => void run(onCancel, msg('Could not cancel the job: {{message}}'))}>{t('Cancel')}</Button>}
        {!active && onDismiss && <Button size="small" color="inherit" disabled={busy} onClick={() => void run(onDismiss, msg('Could not dismiss the job: {{message}}'))}>{t('Dismiss')}</Button>}
        {onUndo && canUndo(job) && <Button size="small" disabled={busy} onClick={() => void run(onUndo, msg('Could not undo it: {{message}}'))}>{t('Undo')}</Button>}
        {retryable && onRetry && (
          <Button size="small" disabled={busy} onClick={() => void run(onRetry, msg('Could not retry the job: {{message}}'))}>{job.status === 'completed' ? t('Run again') : t('Retry')}</Button>
        )}
      </Stack>
    </Paper>
  );
}

/**
 * A header button showing how many of your background jobs run now, opening a drawer that lists them live with
 * progress, failures, Cancel, Retry and Dismiss. Needs an open organization.
 */
export function JobsDrawer({ kind, title = t('Background jobs') }: Readonly<{ kind?: string; title?: string }>) {
  return <JobsButton jobs={useJobs({ kind })} title={title} />;
}

/** The button and the drawer of jobs that were read already; a ring around the button says how far the running ones are. */
export function JobsButton({ jobs, title, onUndo }: Readonly<{ jobs: JobsState; title: string; onUndo?: (id: string) => Promise<unknown> }>) {
  const { session, org } = usePortal();
  const admin = canManage(session, org);
  const [open, setOpen] = useState(false);
  const total = jobs.active.reduce((all, job) => all + job.total, 0);
  const done = jobs.active.reduce((all, job) => all + (job.total && jobProcessed(job)), 0);
  const finishedMine = jobs.items.some((job) => job.mine && !isJobActive(job));
  const clearFinished = async () => {
    try {
      const n = await jobs.dismissFinished();
      notifySuccess(tn(n, 'Cleared {{count}} finished job', 'Cleared {{count}} finished jobs'));
    } catch (err) {
      notifyError(t('Could not clear the finished jobs: {{message}}', { message: (err as Error).message }));
    }
  };
  return (
    <>
      <Tooltip title={title}>
        <IconButton aria-label={t('{{title}} ({{count}} running)', { title, count: jobs.active.length })} onClick={() => setOpen(true)}>
          <Badge badgeContent={jobs.active.length || null} color="primary"><WorkHistory fontSize="small" /></Badge>
          {total > 0 && <CircularProgress variant="determinate" value={(done / total) * 100} size={34} thickness={3} aria-hidden sx={{ position: 'absolute' }} />}
        </IconButton>
      </Tooltip>
      <Drawer anchor="right" open={open} onClose={() => setOpen(false)} slotProps={{ paper: { sx: { width: { xs: '100%', sm: 420 } }, role: 'dialog', 'aria-label': title } }}>
        <Stack direction="row" sx={{ alignItems: 'center', p: 2, pb: 1, gap: 0.5 }}>
          <Typography variant="h6" component="h2" sx={{ flexGrow: 1 }}>{title}</Typography>
          {finishedMine && <Button size="small" color="inherit" onClick={() => void clearFinished()}>{t('Clear finished')}</Button>}
          <Button size="small" color="inherit" onClick={jobs.reload}>{t('Refresh')}</Button>
          <IconButton aria-label={t('Close')} onClick={() => setOpen(false)}><Close /></IconButton>
        </Stack>
        {jobs.loading && <LinearProgress aria-label={t('Loading jobs')} />}
        <Stack spacing={1.25} sx={{ p: 2, pt: 1 }}>
          {jobs.error && <Alert severity="error">{jobs.error.message}</Alert>}
          {!jobs.loading && !jobs.error && jobs.items.length === 0 && <Typography variant="body2" color="text.secondary">{t('No background jobs yet.')}</Typography>}
          {jobs.items.map((job) => (
            <JobProgressCard key={job.id} job={job} toFix={`${orgApi(org.slug)}/jobs/${job.id}/failed-rows`} onCancel={jobs.cancel} onRetry={jobs.retry} onDismiss={job.mine || admin ? jobs.dismiss : undefined} onUndo={onUndo} />
          ))}
        </Stack>
      </Drawer>
    </>
  );
}
