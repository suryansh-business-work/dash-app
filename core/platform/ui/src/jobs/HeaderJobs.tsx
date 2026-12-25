import { useEffect, useRef, useState } from 'react';
import { t } from '../i18n/texts.ts';
import { errorMessage } from '../api.ts';
import { usePortal } from '../context.ts';
import { BULK_DELETE, BULK_RESTORE, IMPORT_LIST, canUndo, undoBulkDelete } from '../engine/bulk.ts';
import { jobStarted, onJobStarted, recordsChanged } from '../engine/happened.ts';
import { isJobActive, useJobs, type Job } from '../engine/jobs.ts';
import { notify, notifyError } from '../feedback/notify.tsx';
import { JobsButton } from './JobsDrawer.tsx';

/**
 * The person's background jobs in the header of every page: how many run and how far they are, what failed, Cancel and
 * Undo. Not there for somebody without a job. It says when a job is done, and the lists it changed load again.
 */
export function HeaderJobs() {
  const { org } = usePortal();
  const [started, setStarted] = useState(false);
  const jobs = useJobs({ pageSize: 10 });
  const undo = async (id: string) => jobStarted(await undoBulkDelete(org.slug, id));
  const seen = useRef(new Map<string, Job['status']>());
  const { track } = jobs;

  useEffect(() => onJobStarted((job) => { setStarted(true); track(job); }), [track]);

  useEffect(() => {
    for (const job of jobs.items) {
      const before = seen.current.get(job.id);
      seen.current.set(job.id, job.status);
      if (before !== 'running' || isJobActive(job)) continue;
      if ([BULK_DELETE, BULK_RESTORE, IMPORT_LIST].includes(job.kind)) recordsChanged((job.params as { module: string }).module);
      notify(job.status === 'completed' ? t('Done: {{job}}', { job: job.label }) : t('Stopped: {{job}}', { job: job.label }), {
        severity: job.status === 'completed' && job.failed === 0 ? 'success' : 'warning',
        duration: 10_000,
        action: canUndo(job) ? { label: t('Undo'), onClick: () => void undo(job.id).catch((err: unknown) => notifyError(errorMessage(err))) } : undefined,
      });
    }
  }, [jobs.items, org.slug]);

  if (!started && jobs.items.length === 0) return null;
  return <JobsButton jobs={jobs} title={t('Background jobs')} onUndo={undo} />;
}
