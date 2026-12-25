import { useMemo } from 'react';
import { t } from '../i18n/texts.ts';
import { orgApi, request } from '../api.ts';
import { usePortal } from '../context.ts';
import type { BulkAction, TableSelection } from '../table/model.ts';
import { moduleListQuery } from '../table/moduleTable.tsx';
import type { Module, PortalRecord } from '../types.ts';
import { jobStarted } from './happened.ts';
import { isJobActive, type Job } from './jobs.ts';

/**
 * Deleting many records at once (core/platform/README.md, "Deleting many records"): a background job every portal has.
 * Its progress shows in the header, and for half an hour after it ended it can be undone as a whole.
 *
 *   POST /api/o/:org/bulk-delete/:module  { ids } or { view, from, to, count } → 201 Job
 *   POST /api/o/:org/jobs/:id/undo        → 201 Job that brings the records back
 */
export const BULK_DELETE = 'bulk-delete';
export const BULK_RESTORE = 'bulk-restore';
/** Records of a list from a file (records/ImportList.tsx). */
export const IMPORT_LIST = 'import-list';
const UNDO_MS = 30 * 60_000;

/** The records a selection stands for, as the server takes them. */
export function whichRecords(selection: TableSelection<PortalRecord>): object {
  if (selection.kind === 'rows') return { ids: selection.ids };
  const { page: _page, pageSize: _size, ...view } = Object.fromEntries(new URLSearchParams(moduleListQuery(selection.query)));
  return { view, count: selection.count, ...(selection.kind === 'range' ? { from: selection.from, to: selection.to } : {}) };
}

export const undoBulkDelete = (org: string, id: string) => request<Job>(`${orgApi(org)}/jobs/${encodeURIComponent(id)}/undo`, { method: 'POST', body: {} });

/** May this job still be undone? */
export function canUndo(job: Job, now = Date.now()): boolean {
  const undone = (job.result as { undone?: boolean } | null)?.undone;
  return job.kind === BULK_DELETE && job.mine && !isJobActive(job) && job.succeeded > 0 && !undone && Date.parse(job.finishedAt!) > now - UNDO_MS;
}

/** The "Delete" action of a module's table: asks, then starts the job. None when only the portal's own actions change the records. */
export function useBulkDelete(module: Module): BulkAction<PortalRecord>[] {
  const { org } = usePortal();
  return useMemo(() => (module.writes === 'extension' ? [] : [{
    id: 'delete',
    label: t('Delete'),
    destructive: true,
    confirm: (count) => t('Delete {{count}} {{name}}? You can undo it for half an hour.', { count, name: (count === 1 ? module.singular : module.name).toLowerCase() }),
    run: async (selection) => jobStarted(await request<Job>(`${orgApi(org.slug)}/bulk-delete/${encodeURIComponent(module.id)}`, { method: 'POST', body: whichRecords(selection) })),
  }]), [module, org.slug]);
}
