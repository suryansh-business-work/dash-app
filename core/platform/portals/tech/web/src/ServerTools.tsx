/** Pieces the pages of the server tools share: what stands in their way, the job at work, and the question why. */
import { Card, formatDateTime, FormDialog, FormText, KeyValues, notifySuccess, sectionPath, SectionHeader, StatusChip, useApi, usePolling, usePortal, useSchemaForm, y, type Tone } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import LinearProgress from '@mui/material/LinearProgress';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import type { ReactNode } from 'react';
import { Link } from 'react-router-dom';
import { Loaded } from './common.tsx';
import { toolPath, type Backups, type Job, type Overview, type Ready } from './serverTools.ts';

/** A button that opens another page of the portal. */
export function Go({ to, children }: Readonly<{ to: string; children: ReactNode }>) {
  const { org } = usePortal();
  return <Button component={Link} to={sectionPath(org.slug, to)} color="inherit" size="small">{children}</Button>;
}

function Blocked({ now, reload }: Readonly<{ now: Exclude<Overview, Ready>; reload: () => void }>) {
  if (!now.configured) {
    return <Alert severity="info">This server has no server tools yet. They start with the next deploy; until then nothing here can be done.</Alert>;
  }
  return <Alert severity="warning" action={<Button color="inherit" size="small" onClick={reload}>Try again</Button>}>{now.why}</Alert>;
}

/** A page of the server tools: its head, and its content once the tools answer. `without`: what is shown on a server that has none. */
export function ToolPage({ title, description, without, children }: Readonly<{
  title: string; description: string; without?: ReactNode; children: (now: Ready, reload: () => void) => ReactNode;
}>) {
  const { org } = usePortal();
  return (
    <Loaded<Overview> path={toolPath(org.slug)}>
      {(now, reload) => (
        <Stack spacing={2}>
          {!now.configured && without ? without : <SectionHeader title={title} description={description} />}
          {!now.reachable && <Blocked now={now} reload={reload} />}
          {now.reachable && now.locked && (
            <Alert severity="info" action={<Go to="secrets">Unlock</Go>}>You can look. To change something, type the code from your email on the Server keys page first.</Alert>
          )}
          {now.reachable && children(now, reload)}
        </Stack>
      )}
    </Loaded>
  );
}

/** The backups and the job at work, read again every three seconds while there is one. */
export function useBackups() {
  const { org } = usePortal();
  const state = useApi<Backups>(toolPath(org.slug, 'backups'));
  usePolling(state.reload, { intervalMs: 3000, enabled: Boolean(state.data?.job) });
  return state;
}

export const JOBS: Record<Job['kind'], string> = { backup: 'Backup', restore: 'Restore', clone: 'Copy to staging', 'app-build': 'Build of apps' };
const JOB_TONES: Record<Job['status'], { label: string; tone: Tone }> = {
  running: { label: 'Running', tone: 'info' }, completed: { label: 'Done', tone: 'good' }, failed: { label: 'Failed', tone: 'bad' },
};
export const JobState = ({ status }: Readonly<{ status: Job['status'] }>) => <StatusChip {...JOB_TONES[status]} />;
export const at = (ms: number) => (ms > 0 ? formatDateTime(new Date(ms).toISOString()) : '—');

export function JobCard({ job, action }: Readonly<{ job: Job; action?: ReactNode }>) {
  const known = job.total > 0;
  return (
    <Card title={`${JOBS[job.kind]} at work`} action={action}>
      <Stack spacing={1.5}>
        <LinearProgress aria-label="Progress" variant={known ? 'determinate' : 'indeterminate'} value={known ? Math.min(100, (job.done / job.total) * 100) : undefined} />
        <Typography variant="body2" role="status">{job.stage}</Typography>
        <KeyValues items={[['What', job.what], [job.kind === 'app-build' ? 'Apps done' : 'Collections done', known ? `${job.done} of ${job.total}` : String(job.done)], ['Asked by', job.by], ['Started', at(job.startedAt)]]} />
        {job.stopped.length > 0 && <Alert severity="warning">Closed until it has ended: {job.stopped.join(', ')}.</Alert>}
      </Stack>
    </Card>
  );
}

export const reason = y.string().trim().min(3, 'Say why, in 3 to 300 characters.').max(300, 'Say why, in 3 to 300 characters.').default('');
const whySchema = y.object({ reason });
export const Reason = () => <FormText name="reason" label="Why" hint="It is kept in the server's activity, with your name." />;

/** Asks why, and does one thing. */
export function WhyDialog({ title, description, submitLabel, danger, done, run, onClose, onDone }: Readonly<{
  title: string; description: ReactNode; submitLabel: string; danger?: boolean; done: string;
  run: (reason: string) => Promise<unknown>; onClose: () => void; onDone: () => void;
}>) {
  const form = useSchemaForm(whySchema, {
    defaultValues: { reason: '' },
    onSubmit: async (typed) => {
      await run(typed.reason);
      notifySuccess(done);
      onDone();
    },
  });
  return <FormDialog form={form} title={title} description={description} submitLabel={submitLabel} danger={danger} onClose={onClose}><Reason /></FormDialog>;
}
